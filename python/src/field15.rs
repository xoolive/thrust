use pyo3::{
    exceptions::{PyOSError, PyValueError},
    prelude::*,
    types::PyDict,
};
use thrust::data::eurocontrol::database::{AirwayDatabase, Endpoint, ResolvedPoint, ResolvedRouteSegment};
use thrust::data::field15::Field15Parser;

#[pyclass]
pub struct AiracDatabase {
    database: AirwayDatabase,
}

impl AiracDatabase {
    pub fn from_database(database: AirwayDatabase) -> Self {
        Self { database }
    }
}

#[pyclass(get_all)]
#[derive(Debug, Clone)]
pub struct Point {
    latitude: f64,
    longitude: f64,
    name: Option<String>,
}

#[pymethods]
impl Point {
    fn __repr__(&self) -> String {
        format!(
            "Point(latitude={:.6}, longitude={:.6}{})",
            self.latitude,
            self.longitude,
            match &self.name {
                Some(name) => format!(", name='{}'", name),
                None => String::new(),
            }
        )
    }

    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("latitude", self.latitude)?;
        d.set_item("longitude", self.longitude)?;
        if let Some(name) = &self.name {
            d.set_item("name", name)?;
        }
        Ok(d.into())
    }
}

impl From<ResolvedPoint> for Point {
    fn from(point: ResolvedPoint) -> Self {
        match point {
            ResolvedPoint::AirportHeliport(airport) => Self {
                latitude: airport.latitude,
                longitude: airport.longitude,
                name: Some(airport.icao),
            },
            ResolvedPoint::Navaid(navaid) => Self {
                latitude: navaid.latitude,
                longitude: navaid.longitude,
                name: navaid.name,
            },
            ResolvedPoint::DesignatedPoint(designated_point) => Self {
                latitude: designated_point.latitude,
                longitude: designated_point.longitude,
                name: Some(designated_point.designator),
            },
            ResolvedPoint::Coordinates { latitude, longitude } => Self {
                latitude,
                longitude,
                name: None,
            },
            ResolvedPoint::None => Self {
                latitude: 0.0,
                longitude: 0.0,
                name: None,
            },
        }
    }
}

#[pyclass(get_all)]
#[derive(Debug, Clone)]
pub struct Segment {
    start: Point,
    end: Point,
    name: Option<String>,
}

#[pymethods]
impl Segment {
    fn __repr__(&self) -> String {
        format!(
            "Segment(start={}, end={}{})",
            self.start.__repr__(),
            self.end.__repr__(),
            match &self.name {
                Some(name) => format!(", name='{}'", name),
                None => String::new(),
            }
        )
    }

    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("start", self.start.to_dict(py)?)?;
        d.set_item("end", self.end.to_dict(py)?)?;
        if let Some(name) = &self.name {
            d.set_item("name", name)?;
        }
        Ok(d.into())
    }
}

impl From<ResolvedRouteSegment> for Segment {
    fn from(segment: ResolvedRouteSegment) -> Self {
        Self {
            start: Point::from(segment.start),
            end: Point::from(segment.end),
            name: segment.name,
        }
    }
}

#[pymethods]
impl AiracDatabase {
    /// AIXM data: a directory of EUROCONTROL zip files, an archive of the
    /// AIP data set of China, or a directory of such archives (the archive
    /// in effect at `when`, or the latest one).
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: String, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let source = crate::aixm::open_source(std::path::Path::new(&path), when)?;
        let database = AirwayDatabase::from_source(source.as_ref()).map_err(|e| PyOSError::new_err(e.to_string()))?;
        Ok(Self { database })
    }

    /// The archives of aiploader in a folder (`<root>/<region>/<country>/<date>.tar.zst`),
    /// in effect at `when` (a datetime, a date or a string; now by default):
    /// for each country and table, the latest edition in effect having it.
    #[staticmethod]
    #[pyo3(signature = (root, when=None))]
    fn from_aiploader(root: String, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let database = AirwayDatabase::from_aiploader(std::path::Path::new(&root), when)
            .map_err(|e| PyOSError::new_err(e.to_string()))?;
        Ok(Self { database })
    }

    /// An export of the SIA (France): the zip file, or a folder of exports
    /// (the one in effect at `when`, the latest one by default).
    #[staticmethod]
    #[pyo3(signature = (path, when=None))]
    fn from_sia_france(path: String, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let edition = crate::aixm::sia_france_edition(std::path::Path::new(&path), crate::airac::when_arg(when)?)?;
        let mut database = AirwayDatabase::default();
        database.add_edition(&edition);
        Ok(Self { database })
    }

    /// A NASR subscription file of the FAA (28-day zip): airports, navaids,
    /// fixes and airways of the United States.
    #[staticmethod]
    fn from_nasr(path: String) -> PyResult<Self> {
        let database = AirwayDatabase::from_nasr(&path).map_err(|e| PyOSError::new_err(e.to_string()))?;
        Ok(Self { database })
    }

    /// The CIFP of the FAA: an archive (`CIFP_YYMMDD.zip`), `FAACIFP18`, or
    /// a folder of archives (the one in effect at `when`, the latest one by
    /// default): airports, navaids, waypoints, SIDs and STARs of the United
    /// States (merge with the NASR for the airways).
    #[staticmethod]
    #[pyo3(signature = (path, when=None))]
    fn from_cifp(path: String, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let database = AirwayDatabase::from_cifp(std::path::Path::new(&path), when)
            .map_err(|e| PyOSError::new_err(e.to_string()))?;
        Ok(Self { database })
    }

    /// The navigation data of X-Plane (a folder or a zip archive), as the
    /// source of last resort of the routes: an empty database (to merge
    /// into the others, last), whose `enrich_route` looks in X-Plane for the
    /// points, airways, SIDs and STARs of a route found nowhere else. The
    /// data are read at the first of them, and only those are added.
    #[staticmethod]
    fn from_xplane(path: String) -> Self {
        let mut database = AirwayDatabase::default();
        database.set_fallback(std::sync::Arc::new(thrust::data::xplane::XPlaneFallback::new(path)));
        Self { database }
    }

    /// The use of the source of last resort (X-Plane), if any: the number
    /// of times it was asked for features of routes, and whether its data
    /// were read.
    fn fallback_stats(&self) -> Option<(usize, bool)> {
        self.database.fallback().map(|f| f.stats())
    }

    /// The number of airports, navaids, designated points and routes.
    fn counts(&self) -> (usize, usize, usize, usize) {
        self.database.counts()
    }

    /// Add the data of another database, to resolve routes crossing both:
    /// points of the same name a few kilometres apart are taken as one.
    fn merge(&mut self, other: &AiracDatabase) {
        self.database.merge(other.database.clone());
    }

    /// Resolve a field 15 route into segments. The departure and arrival
    /// airports (ICAO codes, optional) select the SID and STAR procedures
    /// when the same designator is published for several airports, and
    /// their runways (`origin_runway`, `destination_runway`) the variant of
    /// the procedure published for the runway.
    #[pyo3(signature = (route, origin=None, destination=None, origin_runway=None, destination_runway=None))]
    fn enrich_route(
        &mut self,
        route: String,
        origin: Option<String>,
        destination: Option<String>,
        origin_runway: Option<String>,
        destination_runway: Option<String>,
    ) -> PyResult<Vec<Segment>> {
        let elements = Field15Parser::parse(&route);
        let origin = Endpoint {
            airport: origin.as_deref(),
            runway: origin_runway.as_deref(),
        };
        let destination = Endpoint {
            airport: destination.as_deref(),
            runway: destination_runway.as_deref(),
        };
        // the features found nowhere else, from the source of last resort
        self.database
            .complete_route(&elements, &origin, &destination)
            .map_err(|e| PyOSError::new_err(e.to_string()))?;
        let enriched = self.database.enrich_route_at(elements, origin, destination);
        Ok(enriched.into_iter().map(Segment::from).collect())
    }

    /// The SIDs and STARs of the database (of all the data sets merged) for
    /// a designator, a kind (`SID`, `STAR`), an airport, a runway and a
    /// transition, each when given: all of them.
    #[pyo3(signature = (designator, kind=None, airport=None, runway=None, transition=None))]
    fn procedures(
        &self,
        designator: &str,
        kind: Option<&str>,
        airport: Option<&str>,
        runway: Option<&str>,
        transition: Option<&str>,
    ) -> Vec<crate::procedures::ProcedureRecord> {
        crate::procedures::resolve(
            &self.database.procedure_records(),
            designator,
            kind,
            airport,
            runway,
            transition,
        )
    }
}

/// Parse a raw ICAO field 15 route string into a list of tokens.
///
/// Each token is the JSON form of a Field15Element, as in the WASM binding
/// (parseField15): {"waypoint": "LACOU"}, {"airway": "UM184"}, "DCT",
/// {"SID": "RANUX1A"}, {"STAR": "LORNI1A"}, {"speed": ..., "altitude": ...},
/// {"coords": [lat, lon]}, etc.
#[pyfunction]
fn parse(py: Python<'_>, route: &str) -> PyResult<Py<PyAny>> {
    let elements = Field15Parser::parse(route);
    let json = serde_json::to_string(&elements).map_err(|e| PyValueError::new_err(e.to_string()))?;
    let loads = py.import("json")?.getattr("loads")?;
    Ok(loads.call1((json,))?.unbind())
}

pub fn init(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let m = PyModule::new(py, "field15")?;
    m.add_function(wrap_pyfunction!(parse, &m)?)?;
    m.add_class::<AiracDatabase>()?;
    m.add_class::<Point>()?;
    m.add_class::<Segment>()?;
    Ok(m)
}
