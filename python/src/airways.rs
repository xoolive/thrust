use pyo3::{exceptions::PyOSError, prelude::*, types::PyDict};
use std::path::PathBuf;
use thrust::data::aiploader::Edition;
use thrust::data::eurocontrol::ddr::records::DdrFiles;
use thrust::data::faa::arcgis::{arcgis_features_to_airways, features_values, read_faa_arcgis_folder};
use thrust::data::faa::nasr::{nasr_airways, nasr_point_index, parse_field15_data_from_nasr_zip};
use thrust::data::records::{self, edition_records};

fn normalize_name(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_uppercase()
}

#[pyclass(get_all)]
#[derive(Debug, Clone)]
pub struct AirwayPointRecord {
    code: String,
    raw_code: Option<String>,
    kind: String,
    latitude: f64,
    longitude: f64,
}

#[pymethods]
impl AirwayPointRecord {
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("code", &self.code)?;
        if let Some(raw_code) = &self.raw_code {
            d.set_item("raw_code", raw_code)?;
        }
        d.set_item("kind", &self.kind)?;
        d.set_item("latitude", self.latitude)?;
        d.set_item("longitude", self.longitude)?;
        Ok(d.into())
    }
}

/// An airway (or a procedure: `route_class` `DP` for a SID, `AP` for a
/// STAR) and its points in order.
#[pyclass(get_all)]
#[derive(Debug, Clone)]
pub struct AirwayRecord {
    name: String,
    points: Vec<AirwayPointRecord>,
    source: String,
    route_class: Option<String>,
}

#[pymethods]
impl AirwayRecord {
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("name", &self.name)?;
        d.set_item("source", &self.source)?;
        if let Some(route_class) = &self.route_class {
            d.set_item("route_class", route_class)?;
        }
        let pts = self
            .points
            .iter()
            .map(|p| p.to_dict(py))
            .collect::<PyResult<Vec<_>>>()?;
        d.set_item("points", pts)?;
        Ok(d.into())
    }
}

impl From<records::AirwayRecord> for AirwayRecord {
    fn from(route: records::AirwayRecord) -> Self {
        AirwayRecord {
            name: route.name,
            source: route.source,
            route_class: route.route_class,
            points: route
                .points
                .into_iter()
                .map(|p| AirwayPointRecord {
                    code: p.code,
                    raw_code: Some(p.raw_code).filter(|c| !c.is_empty()),
                    kind: p.kind,
                    latitude: p.latitude,
                    longitude: p.longitude,
                })
                .collect(),
        }
    }
}

pub(crate) fn routes_of(routes: Vec<records::AirwayRecord>) -> Vec<AirwayRecord> {
    routes.into_iter().map(Into::into).collect()
}

pub(crate) fn resolve_route(routes: &[AirwayRecord], name: &str) -> Vec<AirwayRecord> {
    let upper = normalize_name(name);
    routes
        .iter()
        .filter(|route| normalize_name(&route.name) == upper)
        .cloned()
        .collect()
}

fn os_error(e: impl std::fmt::Display) -> PyErr {
    PyOSError::new_err(e.to_string())
}

macro_rules! airway_methods {
    ($name:ident, { $($constructor:tt)* }) => {
        #[pymethods]
        impl $name {
            $($constructor)*

            /// The airways (or procedures) of this name.
            fn resolve_airway(&self, name: String) -> Vec<AirwayRecord> {
                resolve_route(&self.routes, &name)
            }

            /// The airways (and procedures).
            fn list_airways(&self) -> Vec<AirwayRecord> {
                self.routes.clone()
            }
        }
    };
}

/// The ATS routes of AIXM 5.1 data (EUROCONTROL, the AIP data set of
/// China), in effect at `when` for a folder of archives.
#[pyclass]
pub struct AixmAirwaysSource {
    routes: Vec<AirwayRecord>,
}

airway_methods!(AixmAirwaysSource, {
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let source = crate::aixm::open_source(&path, when)?;
        let dataset = thrust::data::core::aixm51::dataset::parse_aixm_dataset(source.as_ref()).map_err(os_error)?;
        Ok(Self {
            routes: routes_of(dataset.airways),
        })
    }
});

/// The airways of a NASR subscription file.
#[pyclass]
pub struct NasrAirwaysSource {
    routes: Vec<AirwayRecord>,
}

airway_methods!(NasrAirwaysSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let data = parse_field15_data_from_nasr_zip(path).map_err(os_error)?;
        let index = nasr_point_index(&data.points);
        Ok(Self {
            routes: routes_of(nasr_airways(&index, data.airways)),
        })
    }
});

/// The ATS routes of the FAA open data (a folder of the files of
/// `thrust.faa.download_faa_arcgis`), their points resolved through the
/// designated points and navaids.
#[pyclass]
pub struct FaaArcgisAirwaysSource {
    routes: Vec<AirwayRecord>,
}

airway_methods!(FaaArcgisAirwaysSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let data = read_faa_arcgis_folder(&path).map_err(os_error)?;
        let mut features = features_values(&data.ats_routes);
        features.extend(features_values(&data.designated_points));
        features.extend(features_values(&data.navaid_components));
        Ok(Self {
            routes: routes_of(arcgis_features_to_airways(&features)),
        })
    }
});

/// The airways of a DDR data set (a folder or a zip archive).
#[pyclass]
pub struct DdrAirwaysSource {
    routes: Vec<AirwayRecord>,
}

airway_methods!(DdrAirwaysSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let files = DdrFiles::from_path(&path).map_err(os_error)?;
        Ok(Self {
            routes: routes_of(files.airways().map_err(os_error)?),
        })
    }
});

/// The ATS routes and procedures of the archives of aiploader in a folder
/// (`<root>/<region>/<country>/<date>.tar.zst`), in effect at `when` (a datetime, a
/// date or a string; now if None): one record per route and country.
#[pyclass]
pub struct AiploaderAirwaysSource {
    routes: Vec<AirwayRecord>,
}

airway_methods!(AiploaderAirwaysSource, {
    #[new]
    #[pyo3(signature = (root, when=None, country=None))]
    fn new(root: PathBuf, when: Option<&Bound<'_, PyAny>>, country: Option<String>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let editions = thrust::data::aiploader::at_country(&root, when, country.as_deref()).map_err(os_error)?;
        let editions: Vec<&Edition> = editions.iter().collect();
        Ok(Self {
            routes: routes_of(edition_records(&editions, "aiploader").airways),
        })
    }
});

/// The ATS routes of an export of the SIA (France): `path` is the zip file,
/// or a folder of exports (the one in effect at `when`, the latest one if
/// None).
#[pyclass]
pub struct SiaFranceAirwaysSource {
    routes: Vec<AirwayRecord>,
}

airway_methods!(SiaFranceAirwaysSource, {
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let edition = crate::aixm::sia_france_edition(&path, crate::airac::when_arg(when)?)?;
        Ok(Self {
            routes: routes_of(edition_records(&[&edition], thrust::data::sia_france::LABEL).airways),
        })
    }
});

pub fn init(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let m = PyModule::new(py, "airways")?;
    m.add_class::<AirwayPointRecord>()?;
    m.add_class::<AirwayRecord>()?;
    m.add_class::<AixmAirwaysSource>()?;
    m.add_class::<NasrAirwaysSource>()?;
    m.add_class::<FaaArcgisAirwaysSource>()?;
    m.add_class::<DdrAirwaysSource>()?;
    m.add_class::<AiploaderAirwaysSource>()?;
    m.add_class::<SiaFranceAirwaysSource>()?;
    Ok(m)
}
