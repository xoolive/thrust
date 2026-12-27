//! Swift bindings (UniFFI) for thrust: a resolver of flight plan routes on
//! the AIRAC data of several providers (EUROCONTROL, the AIP data set of
//! China, aiploader, the SIA, the FAA, X-Plane), as the resolver of the
//! traffic library in Python, and the navaids and airports of these
//! providers, merged.
//!
//! The application says where the data of each provider is; for the date of
//! a flight, the cycle of each provider is selected, read on first use (then
//! kept), and the providers are merged, so that a route crossing them is
//! resolved.

use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use thrust::data::eurocontrol::database::{ResolvedPoint, ResolvedRoute, ResolvedRouteSegment};
use thrust::data::field15::{Connector, Field15Element, Field15Parser, Point as FiledPoint};
use thrust::data::oceanic::{expand_tracks, OceanicTrack};
use thrust::data::sources::{AiracSources, SelectedSource};
use thrust::data::{core::aixm51::dataset::AirportRecord, navaid::NavpointRecord};

uniffi::setup_scaffolding!();

/// Why a call failed.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ThrustError {
    /// No data, or data that could not be read.
    #[error("{0}")]
    Data(String),
}

impl From<thrust::error::ThrustError> for ThrustError {
    fn from(error: thrust::error::ThrustError) -> Self {
        ThrustError::Data(error.to_string())
    }
}

/// The library version.
#[uniffi::export]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Downloads the NASR subscription file of an AIRAC cycle (`2613`) into a
/// folder, under its official name; a file already there is kept. Its path.
#[uniffi::export]
pub fn download_nasr(folder: String, airac: String) -> Result<String, ThrustError> {
    Ok(thrust::data::faa::nasr::download_nasr(folder, &airac)?
        .display()
        .to_string())
}

/// Downloads the archive of the CIFP of an AIRAC cycle into a folder (a
/// file already there is kept): an error for a cycle not yet published.
/// Its path.
#[uniffi::export]
pub fn download_cifp(folder: String, airac: String) -> Result<String, ThrustError> {
    Ok(thrust::data::faa::cifp::download_cifp(folder, &airac)?
        .display()
        .to_string())
}

/// Downloads the layers of the open data portal of the FAA (ArcGIS) into a
/// folder, replacing those there. Their paths.
#[uniffi::export]
pub fn download_faa_arcgis(folder: String) -> Result<Vec<String>, ThrustError> {
    Ok(thrust::data::faa::arcgis::download_faa_arcgis(folder)?
        .iter()
        .map(|p| p.display().to_string())
        .collect())
}

/// A point of a route.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Point {
    /// The designator (fix, navaid), the ICAO code (airport), or none
    /// (coordinates).
    pub name: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    /// `airport`, `navaid`, `fix` or `coordinates`.
    pub kind: String,
}

impl Point {
    fn from_resolved(point: ResolvedPoint) -> Option<Self> {
        if matches!(point, ResolvedPoint::None) {
            return None;
        }
        let (name, latitude, longitude, kind) = point_parts(point);
        Some(Point {
            name,
            latitude,
            longitude,
            kind: kind.to_string(),
        })
    }
}

/// The name, position and kind of a resolved point.
fn point_parts(point: ResolvedPoint) -> (Option<String>, f64, f64, &'static str) {
    match point {
        ResolvedPoint::AirportHeliport(a) => (Some(a.icao), a.latitude, a.longitude, "airport"),
        ResolvedPoint::Navaid(n) => (n.name, n.latitude, n.longitude, "navaid"),
        ResolvedPoint::DesignatedPoint(p) => (Some(p.designator), p.latitude, p.longitude, "fix"),
        ResolvedPoint::Coordinates { latitude, longitude } => (None, latitude, longitude, "coordinates"),
        ResolvedPoint::None => (None, 0.0, 0.0, "none"),
    }
}

/// A segment of a route: between two points, along an airway or a
/// procedure (`name`), or direct (no name).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Segment {
    pub start: Point,
    pub end: Point,
    pub name: Option<String>,
    /// False when the segment stands, as a straight line, for what the data
    /// do not know: an airway or a track of the flight plan not found, or
    /// points of the flight plan left out.
    pub resolved: bool,
}

impl Segment {
    fn from_resolved(segment: ResolvedRouteSegment) -> Option<Self> {
        Some(Segment {
            start: Point::from_resolved(segment.start)?,
            end: Point::from_resolved(segment.end)?,
            name: segment.name,
            resolved: true,
        })
    }
}

/// A navaid (VOR, DME, TACAN, NDB, ILS…), merged from the providers: the
/// record of the best source (the official ones first), completed by the
/// others (X-Plane completes the frequency, the elevation and the range).
/// A volume of a flight information region: its boundary.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Fir {
    /// `CZQX`.
    pub designator: String,
    /// `GANDER FLIGHT INFORMATION REGION`.
    pub name: Option<String>,
    pub latitudes: Vec<f64>,
    pub longitudes: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Navaid {
    /// The code to look the navaid up with (`CGN`).
    pub code: String,
    pub name: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    /// `VOR`, `VOR/DME`, `VORTAC`, `TACAN`, `DME`, `NDB`, `ILS/DME`…
    pub r#type: Option<String>,
    /// The type as published by the source (`VOR_DME`, `DME`…).
    pub point_type: Option<String>,
    /// MHz, or kHz for an NDB; for a DME or a TACAN, the paired VHF
    /// frequency.
    pub frequency: Option<f64>,
    /// The channel of a DME or a TACAN (`82Y`).
    pub channel: Option<String>,
    /// The operational status, as published (`OPERATIONAL IFR`,
    /// `SHUTDOWN`…).
    pub status: Option<String>,
    /// The hours of service, as published (`H24`, `HO`).
    pub hours: Option<String>,
    /// Whether it is in service, if known.
    pub in_service: Option<bool>,
    /// The declination of the station (the zero radial of a VOR from true
    /// north), degrees east positive.
    pub declination: Option<f64>,
    /// The magnetic variation at the navaid, degrees east positive.
    pub magnetic_variation: Option<f64>,
    /// Feet.
    pub elevation: Option<f64>,
    /// Nautical miles (as X-Plane publishes it: 130 en route, 40, 25).
    pub range: Option<f64>,
    /// The ICAO region (`LF`).
    pub region: Option<String>,
    /// The source of the record (`sia_france`, `eurocontrol_aixm`,
    /// `xplane`…).
    pub source: String,
}

impl From<NavpointRecord> for Navaid {
    fn from(record: NavpointRecord) -> Self {
        Navaid {
            code: record.code,
            name: record.name,
            latitude: record.latitude,
            longitude: record.longitude,
            r#type: record.r#type.map(|t| t.to_string()),
            point_type: record.point_type,
            frequency: record.frequency,
            channel: record.channel,
            status: record.status,
            hours: record.hours,
            in_service: record.in_service,
            declination: record.declination,
            magnetic_variation: record.magnetic_variation,
            elevation: record.elevation,
            range: record.range,
            region: record.region,
            source: record.source,
        }
    }
}

/// An airport, merged from the providers.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Airport {
    pub code: String,
    pub icao: Option<String>,
    pub iata: Option<String>,
    pub name: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    pub region: Option<String>,
    pub source: String,
    /// `airport`, `heliport`, `airport_heliport`, `landing_site`, when the
    /// source says (AIXM).
    pub kind: Option<String>,
}

impl From<AirportRecord> for Airport {
    fn from(record: AirportRecord) -> Self {
        Airport {
            code: record.code,
            icao: record.icao,
            iata: record.iata,
            name: record.name,
            latitude: record.latitude,
            longitude: record.longitude,
            region: record.region,
            source: record.source,
            kind: record.kind,
        }
    }
}

/// The data of a provider selected for a date.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Source {
    /// `eurocontrol`, `eaipchina`, `aiploader`, `sia`, `faa`, `xplane`…
    pub family: String,
    /// `eurocontrol_aixm`, `eaipchina_aixm`, `sia_france`, `faa_nasr`,
    /// `faa_cifp`, `faa_arcgis`, `xplane`…
    pub label: String,
    /// The folder or archive read.
    pub path: String,
    pub airac: Option<String>,
    /// Whether it is the cycle in effect at the date, or the closest one
    /// available.
    pub exact: bool,
}

impl From<SelectedSource> for Source {
    fn from(source: SelectedSource) -> Self {
        Source {
            family: source.family,
            label: source.label,
            path: source.path.to_string_lossy().into_owned(),
            airac: source.airac,
            exact: source.exact,
        }
    }
}

/// A date given as seconds since 1970 (UTC), or none for the latest data.
fn date(when: Option<f64>) -> Option<DateTime<Utc>> {
    when.and_then(|t| DateTime::from_timestamp(t.floor() as i64, 0))
}

/// Resolves flight plan routes on the AIRAC data of several providers.
#[derive(uniffi::Object, Default)]
pub struct Resolver {
    sources: RwLock<AiracSources>,
    /// A folder of North Atlantic Tracks, one JSON file per date
    /// (`2025-09-14.json`, in the format of `thrust.oceanic`).
    nat: RwLock<Option<std::path::PathBuf>>,
}

/// The tracks of the files of the days around a date.
fn tracks_around(folder: &std::path::Path, when: DateTime<Utc>) -> Vec<OceanicTrack> {
    (-1..=1)
        .filter_map(|days| {
            let day = when + chrono::Duration::days(days);
            let path = folder.join(format!("{}.json", day.format("%Y-%m-%d")));
            let content = std::fs::read_to_string(path).ok()?;
            serde_json::from_str::<Vec<OceanicTrack>>(&content).ok()
        })
        .flatten()
        .collect()
}

/// Marks the segments standing for what the data do not know: a direct
/// segment where the flight plan has an airway or a track between its two
/// points, or a segment over points of the flight plan left out.
fn mark_unresolved(elements: &[Field15Element], segments: &mut [Segment]) {
    // the named points of the flight plan, and the connector before each
    let mut filed: Vec<(String, Option<String>)> = vec![];
    let mut connector: Option<String> = None;
    for element in elements {
        match element {
            Field15Element::Point(FiledPoint::Waypoint(name)) => {
                filed.push((name.clone(), connector.take()));
            }
            Field15Element::Point(_) => filed.push((String::new(), connector.take())),
            Field15Element::Connector(Connector::Direct) => connector = None,
            Field15Element::Connector(Connector::Airway(name)) => connector = Some(name.clone()),
            Field15Element::Connector(Connector::Nat(name)) => connector = Some(name.clone()),
            _ => {}
        }
    }
    let mut from = 0;
    for segment in segments.iter_mut() {
        let (Some(start), Some(end)) = (&segment.start.name, &segment.end.name) else {
            continue;
        };
        let Some(i) = filed[from..].iter().position(|(n, _)| n == start).map(|i| i + from) else {
            continue;
        };
        let Some(j) = filed[i + 1..].iter().position(|(n, _)| n == end).map(|j| j + i + 1) else {
            continue;
        };
        from = i;
        let skipped = j > i + 1;
        let unknown_airway = segment.name.is_none() && filed[j].1.is_some();
        if skipped || unknown_airway {
            segment.resolved = false;
        }
    }
}

#[uniffi::export]
impl Resolver {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// EUROCONTROL AIXM data: a folder of AIXM zip files, or a folder of
    /// such folders (`AIRAC_2612`), one per cycle.
    pub fn eurocontrol(&self, path: String) {
        self.sources.write().expect("lock").set_eurocontrol(path);
    }

    /// The AIP data set of China: an archive (`CN_AIP-DS_*.zip`), or a folder
    /// of archives.
    pub fn eaipchina(&self, path: String) {
        self.sources.write().expect("lock").set_eaipchina(path);
    }

    /// The archives of aiploader (`<root>/<region>/<country>/<date>.tar.zst`: Japan,
    /// Korea, Kazakhstan, Uzbekistan, Turkmenistan…).
    pub fn aiploader(&self, path: String) {
        self.sources.write().expect("lock").set_aiploader(path);
    }

    /// FAA NASR subscription files (`28DaySubscription_Effective_*.zip`): a
    /// zip, or a folder of them.
    pub fn nasr(&self, path: String) {
        self.sources.write().expect("lock").set_nasr(path);
    }

    /// The exports of the SIA (France): a zip
    /// (`export_xml_bd_sia_<date>-v<NN>.zip`), or a folder of them.
    pub fn sia_france(&self, path: String) {
        self.sources.write().expect("lock").set_sia_france(path);
    }

    /// The CIFP of the FAA: an archive (`CIFP_YYMMDD.zip`), `FAACIFP18`, or
    /// a folder of archives.
    pub fn cifp(&self, path: String) {
        self.sources.write().expect("lock").set_cifp(path);
    }

    /// The layers of the open data portal of the FAA, in a folder (not by
    /// cycle).
    pub fn arcgis(&self, path: String) {
        self.sources.write().expect("lock").set_arcgis(path);
    }

    /// The navigation data of X-Plane: a folder or a zip archive, or a
    /// folder of them named after their cycle. An open source: it completes
    /// the navaids of the others (frequency, elevation, range), and the
    /// routes found nowhere else.
    pub fn xplane(&self, path: String) {
        self.sources.write().expect("lock").set_xplane(path);
    }

    /// The DDR data sets of EUROCONTROL: an archive, or a folder of
    /// archives named after their cycle (`ENV_PostOPS_AIRAC_2111_….zip`).
    /// Read before the AIXM data of EUROCONTROL when these lack the cycle.
    pub fn eurocontrol_ddr(&self, path: String) {
        self.sources.write().expect("lock").set_eurocontrol_ddr(path);
    }

    /// The AIXM 5.1 data sets some countries publish, in the layout of
    /// EUROCONTROL: `<path>/<country>/AIRAC_2613/AirportHeliport.BASELINE.zip`.
    pub fn open_aixm(&self, path: String) {
        self.sources.write().expect("lock").set_open_aixm(path);
    }

    /// Leaves aside some countries of a provider by countries (`aiploader`,
    /// `open_aixm`): the names of their folders (`japan`, `uk`), in place of
    /// those left aside before.
    pub fn exclude_countries(&self, label: String, countries: Vec<String>) {
        self.sources
            .write()
            .expect("lock")
            .set_excluded_countries(&label, countries);
    }

    /// North Atlantic Tracks: a folder of JSON files, one per date
    /// (`2025-09-14.json`), to expand the tracks of the routes (`NATD`).
    pub fn nat(&self, path: String) {
        *self.nat.write().expect("lock") = Some(path.into());
    }

    /// A cycle missing (AIRAC 2611 on 15 November 2026): the following one
    /// if closer in time (2612, from 26 November), rather than the latest
    /// one before (2606). For the whole process; off by default.
    pub fn closest_cycle(&self, closest: bool) {
        thrust::data::airac::set_closest_cycle(closest);
    }

    /// The data of each provider for a date (seconds since 1970, UTC), or
    /// the latest data.
    pub fn sources(&self, when: Option<f64>) -> Result<Vec<Source>, ThrustError> {
        let sources = self.sources.read().expect("lock");
        Ok(sources.select(date(when))?.into_iter().map(Source::from).collect())
    }

    /// Reads the data for a date ahead of time (it is otherwise read on the
    /// first route).
    pub fn load(&self, when: Option<f64>) -> Result<(), ThrustError> {
        self.sources.read().expect("lock").database(date(when))?;
        Ok(())
    }

    /// The navaids of the providers in effect at a date (seconds since 1970,
    /// UTC), or of the latest data, merged: one per station (a VOR/DME
    /// may be published as a VOR and a DME at the same place).
    pub fn navaids(&self, when: Option<f64>) -> Result<Vec<Navaid>, ThrustError> {
        let points = self.sources.read().expect("lock").navaids(date(when))?;
        Ok(points
            .into_iter()
            .filter(|p| p.kind == "navaid")
            .map(Navaid::from)
            .collect())
    }

    /// The flight information regions of the EUROCONTROL AIXM data of the
    /// cycle in effect at a date (seconds since 1970, UTC), or of the latest
    /// one, one per volume: the place of a point at sea (Gander, Shanwick).
    pub fn firs(&self, when: Option<f64>) -> Result<Vec<Fir>, ThrustError> {
        let firs = self.sources.read().expect("lock").firs(date(when))?;
        Ok(firs
            .into_iter()
            .map(|a| Fir {
                designator: a.designator,
                name: a.name,
                latitudes: a.coordinates.iter().map(|c| c.1).collect(),
                longitudes: a.coordinates.iter().map(|c| c.0).collect(),
            })
            .collect())
    }

    /// The fixes (designated points) of the providers in effect at a date,
    /// or of the latest data, whose code starts with `prefix` (`NARA`:
    /// NARAK), merged: one per point.
    pub fn fixes(&self, prefix: String, when: Option<f64>) -> Result<Vec<Navaid>, ThrustError> {
        let points = self
            .sources
            .read()
            .expect("lock")
            .navpoints_starting(&prefix, date(when))?;
        Ok(points
            .into_iter()
            .filter(|p| p.kind == "fix")
            .map(Navaid::from)
            .collect())
    }

    /// The airports of the providers in effect at a date, or of the latest
    /// data, merged.
    pub fn airports(&self, when: Option<f64>) -> Result<Vec<Airport>, ThrustError> {
        let airports = self.sources.read().expect("lock").airports(date(when))?;
        Ok(airports.into_iter().map(Airport::from).collect())
    }

    /// The segments of a field 15 route (with or without its speed and
    /// level groups), resolved on the data in effect at `when`. The
    /// departure and arrival airports select the SID and STAR procedures.
    /// What the data do not know is left out: a direct segment joins the
    /// points around it, without name.
    pub fn parse_route(
        &self,
        route: String,
        origin: Option<String>,
        destination: Option<String>,
        when: Option<f64>,
    ) -> Result<Vec<Segment>, ThrustError> {
        let database = self.sources.read().expect("lock").database(date(when))?;
        let elements = Field15Parser::parse(&route);
        let mut segments =
            database.enrich_route_with_airports(elements.clone(), origin.as_deref(), destination.as_deref());
        if let (Some(folder), Some(moment)) = (self.nat.read().expect("lock").as_ref(), date(when)) {
            let tracks = tracks_around(folder, moment);
            segments = expand_tracks(&elements, segments, &tracks, moment);
        }
        let mut segments: Vec<Segment> = segments.into_iter().filter_map(Segment::from_resolved).collect();
        mark_unresolved(&elements, &mut segments);
        Ok(segments)
    }

    /// The segments of a SID (`departure`) or a STAR published for an
    /// airport (or, when not published there, for any airport); empty when
    /// the data do not have it.
    pub fn procedure(
        &self,
        designator: String,
        airport: String,
        departure: bool,
        when: Option<f64>,
    ) -> Result<Vec<Segment>, ThrustError> {
        let database = self.sources.read().expect("lock").database(date(when))?;
        let routes: Vec<ResolvedRoute> = if departure {
            database.resolve_sid_routes_at(&designator, Some(&airport))
        } else {
            database.resolve_star_routes_at(&designator, Some(&airport))
        };
        let name = Some(designator);
        Ok(routes
            .into_iter()
            .next()
            .map(|route| route.segments)
            .unwrap_or_default()
            .into_iter()
            .filter_map(Segment::from_resolved)
            .map(|segment| Segment {
                name: name.clone(),
                ..segment
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(name: &str) -> Point {
        Point {
            name: Some(name.to_string()),
            latitude: 0.0,
            longitude: 0.0,
            kind: "fix".to_string(),
        }
    }

    fn segment(start: &str, end: &str, name: Option<&str>) -> Segment {
        Segment {
            start: point(start),
            end: point(end),
            name: name.map(str::to_string),
            resolved: true,
        }
    }

    #[test]
    fn unresolved_segments() {
        // Y644 found, N147 not found (direct), UNKWN left out
        let elements = Field15Parser::parse("AGAVO Y644 EGOBA DCT OTBOR N147 ELAHA DCT UNKWN DCT ARBOL DCT KCC");
        let mut segments = vec![
            segment("AGAVO", "RILRO", Some("Y644")),
            segment("RILRO", "EGOBA", Some("Y644")),
            segment("EGOBA", "OTBOR", None),
            segment("OTBOR", "ELAHA", None),
            segment("ELAHA", "ARBOL", None),
            segment("ARBOL", "KCC", None),
        ];
        mark_unresolved(&elements, &mut segments);
        let flags: Vec<bool> = segments.iter().map(|s| s.resolved).collect();
        assert_eq!(flags, vec![true, true, true, false, false, true]);
    }
}
