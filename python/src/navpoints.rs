use pyo3::{
    exceptions::{PyOSError, PyValueError},
    prelude::*,
    types::PyDict,
};
use std::path::PathBuf;
use thrust::data::aiploader::Edition;
use thrust::data::eurocontrol::ddr::records::DdrFiles;
use thrust::data::faa::arcgis::{arcgis_navpoints, features_values, read_faa_arcgis_folder};
use thrust::data::faa::nasr::{nasr_navpoints, parse_field15_data_from_nasr_zip};
use thrust::data::navaid::{self, PointType};
use thrust::data::records::edition_records;

/// A navigation point (navaid or fix). For a navaid: its `type` (`VOR`,
/// `VOR/DME`, `VORTAC`, `TACAN`, `DME`, `NDB`, `ILS/DME`…), `frequency`
/// (MHz, kHz for an NDB; for a DME or a TACAN, the VHF frequency paired with
/// its channel), `channel` (`82Y`), `status` and `hours` as published,
/// whether it is `in_service`, the `declination` of the station (the zero
/// radial of a VOR) and the `magnetic_variation` of the place, as published
/// (degrees, east positive), its `elevation` (feet) and `range` (nautical
/// miles, as X-Plane publishes it). For a fix, its `type` (`WAYPOINT`,
/// `REPORTING`, `FIX`…).
#[pyclass(get_all)]
#[derive(Debug, Clone)]
pub struct NavpointRecord {
    code: String,
    kind: String,
    latitude: f64,
    longitude: f64,
    name: Option<String>,
    identifier: Option<String>,
    point_type: Option<String>,
    description: Option<String>,
    frequency: Option<f64>,
    region: Option<String>,
    source: String,
    #[pyo3(name = "type")]
    type_: Option<String>,
    channel: Option<String>,
    status: Option<String>,
    hours: Option<String>,
    in_service: Option<bool>,
    declination: Option<f64>,
    magnetic_variation: Option<f64>,
    elevation: Option<f64>,
    range: Option<f64>,
}

impl From<navaid::NavpointRecord> for NavpointRecord {
    fn from(point: navaid::NavpointRecord) -> Self {
        NavpointRecord {
            code: point.code,
            kind: point.kind,
            latitude: point.latitude,
            longitude: point.longitude,
            name: point.name,
            identifier: Some(point.identifier),
            point_type: point.point_type,
            description: point.description,
            frequency: point.frequency,
            region: point.region,
            source: point.source,
            type_: point.r#type.map(|t| t.to_string()),
            channel: point.channel,
            status: point.status,
            hours: point.hours,
            in_service: point.in_service,
            declination: point.declination,
            magnetic_variation: point.magnetic_variation,
            elevation: point.elevation,
            range: point.range,
        }
    }
}

impl From<NavpointRecord> for navaid::NavpointRecord {
    fn from(point: NavpointRecord) -> Self {
        navaid::NavpointRecord {
            code: point.code,
            identifier: point.identifier.unwrap_or_default(),
            kind: point.kind,
            name: point.name,
            latitude: point.latitude,
            longitude: point.longitude,
            description: point.description,
            frequency: point.frequency,
            point_type: point.point_type,
            region: point.region,
            source: point.source,
            r#type: point.type_.as_deref().and_then(PointType::parse),
            channel: point.channel,
            status: point.status,
            hours: point.hours,
            in_service: point.in_service,
            declination: point.declination,
            magnetic_variation: point.magnetic_variation,
            elevation: point.elevation,
            range: point.range,
        }
    }
}

#[pymethods]
impl NavpointRecord {
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("code", &self.code)?;
        d.set_item("kind", &self.kind)?;
        d.set_item("latitude", self.latitude)?;
        d.set_item("longitude", self.longitude)?;
        d.set_item("source", &self.source)?;
        macro_rules! optional {
            ($($key:literal => $value:expr),+ $(,)?) => {
                $(if let Some(value) = &$value {
                    d.set_item($key, value)?;
                })+
            };
        }
        optional!(
            "name" => self.name,
            "identifier" => self.identifier,
            "point_type" => self.point_type,
            "description" => self.description,
            "frequency" => self.frequency,
            "region" => self.region,
            "type" => self.type_,
            "channel" => self.channel,
            "status" => self.status,
            "hours" => self.hours,
            "in_service" => self.in_service,
            "declination" => self.declination,
            "magnetic_variation" => self.magnetic_variation,
            "elevation" => self.elevation,
            "range" => self.range,
        );
        Ok(d.into())
    }

    fn __repr__(&self) -> String {
        let mut text = format!("NavpointRecord({:?}, kind={:?}", self.code, self.kind);
        if let Some(t) = &self.type_ {
            text.push_str(&format!(", type={t:?}"));
        }
        if let Some(f) = self.frequency {
            text.push_str(&format!(", frequency={f}"));
        }
        if let Some(c) = &self.channel {
            text.push_str(&format!(", channel={c:?}"));
        }
        text.push_str(&format!(", source={:?})", self.source));
        text
    }
}

pub(crate) fn records(points: Vec<navaid::NavpointRecord>) -> Vec<NavpointRecord> {
    points.into_iter().map(Into::into).collect()
}

pub(crate) fn filter_points(points: &[NavpointRecord], code: Option<&str>, kind: Option<&str>) -> Vec<NavpointRecord> {
    let upper = code.map(str::to_uppercase);
    points
        .iter()
        .filter(|record| upper.as_ref().is_none_or(|u| record.code == *u))
        .filter(|record| kind.is_none_or(|k| record.kind == k))
        .cloned()
        .collect()
}

macro_rules! lookup_methods {
    ($name:ident, { $($constructor:tt)* }) => {
        #[pymethods]
        impl $name {
            $($constructor)*

            /// The points of this code (and kind: `fix` or `navaid`).
            #[pyo3(signature = (code, kind=None))]
            fn resolve_point(&self, code: String, kind: Option<String>) -> Vec<NavpointRecord> {
                filter_points(&self.points, Some(&code), kind.as_deref())
            }

            /// The points (of a kind: `fix` or `navaid`).
            #[pyo3(signature = (kind=None))]
            fn list_points(&self, kind: Option<String>) -> Vec<NavpointRecord> {
                filter_points(&self.points, None, kind.as_deref())
            }
        }
    };
}

fn os_error(e: impl std::fmt::Display) -> PyErr {
    PyOSError::new_err(e.to_string())
}

/// The designated points and navaids of AIXM 5.1 data (EUROCONTROL, the
/// AIP data set of China: with the frequencies and channels of the VOR,
/// DME, NDB equipment).
#[pyclass]
pub struct AixmNavpointsSource {
    points: Vec<NavpointRecord>,
}

lookup_methods!(AixmNavpointsSource, {
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let source = crate::aixm::open_source(&path, when)?;
        let dataset = thrust::data::core::aixm51::dataset::parse_aixm_dataset(source.as_ref()).map_err(os_error)?;
        Ok(Self {
            points: records(dataset.navaids),
        })
    }
});

/// The fixes and navaids of a NASR subscription file (with the type,
/// frequency, channel, status and hours of the navaids).
#[pyclass]
pub struct NasrNavpointsSource {
    points: Vec<NavpointRecord>,
}

lookup_methods!(NasrNavpointsSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let data = parse_field15_data_from_nasr_zip(path).map_err(os_error)?;
        Ok(Self {
            points: records(nasr_navpoints(&data.points)),
        })
    }
});

/// The fixes and navaids of the FAA open data (a folder of the files of
/// `thrust.faa.download_faa_arcgis`): a navaid is the components of a
/// navigation system (VOR and TACAN: a VORTAC).
#[pyclass]
pub struct FaaArcgisNavpointsSource {
    points: Vec<NavpointRecord>,
}

lookup_methods!(FaaArcgisNavpointsSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let data = read_faa_arcgis_folder(&path).map_err(os_error)?;
        let mut features = features_values(&data.designated_points);
        features.extend(features_values(&data.navaid_components));
        Ok(Self {
            points: records(arcgis_navpoints(&features)),
        })
    }
});

/// The points of a DDR data set (a folder or a zip archive): `NA` navaids
/// (of no known type), `WP` waypoints and `DB` fixes.
#[pyclass]
pub struct DdrNavpointsSource {
    points: Vec<NavpointRecord>,
}

lookup_methods!(DdrNavpointsSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let files = DdrFiles::from_path(&path).map_err(os_error)?;
        Ok(Self {
            points: records(files.navpoints().map_err(os_error)?),
        })
    }
});

/// The fixes and navaids of editions of aiploader (or of an export of the
/// SIA), once each.
fn edition_points(editions: &[&Edition], source: &str) -> Vec<NavpointRecord> {
    records(edition_records(editions, source).navaids)
}

/// The fixes and navaids of the archives of aiploader in a folder
/// (`<root>/<region>/<country>/<date>.tar.zst`), in effect at `when` (a datetime, a
/// date or a string; now if None): the navaids with their type,
/// frequency, channel and hours.
#[pyclass]
pub struct AiploaderNavpointsSource {
    points: Vec<NavpointRecord>,
}

lookup_methods!(AiploaderNavpointsSource, {
    #[new]
    #[pyo3(signature = (root, when=None, country=None))]
    fn new(root: PathBuf, when: Option<&Bound<'_, PyAny>>, country: Option<String>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let editions = thrust::data::aiploader::at_country(&root, when, country.as_deref()).map_err(os_error)?;
        let editions: Vec<&Edition> = editions.iter().collect();
        Ok(Self {
            points: edition_points(&editions, "aiploader"),
        })
    }
});

/// The designated points and navaids of an export of the SIA (France):
/// `path` is the zip file, or a folder of exports (the one in effect at
/// `when`, the latest one if None); the navaids with their frequency,
/// channel and hours.
#[pyclass]
pub struct SiaFranceNavpointsSource {
    points: Vec<NavpointRecord>,
}

lookup_methods!(SiaFranceNavpointsSource, {
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let edition = crate::aixm::sia_france_edition(&path, crate::airac::when_arg(when)?)?;
        Ok(Self {
            points: edition_points(&[&edition], thrust::data::sia_france::LABEL),
        })
    }
});

/// A point as a NavpointRecord, or a mapping (a payload: `code`, `source`,
/// `latitude`, `longitude`, `type` or `point_type`, `frequency`, `channel`,
/// `status`…).
fn navpoint_of(value: &Bound<'_, PyAny>) -> PyResult<navaid::NavpointRecord> {
    if let Ok(record) = value.cast::<NavpointRecord>() {
        return Ok(record.borrow().clone().into());
    }
    let get = |key: &str| -> PyResult<Option<Bound<'_, PyAny>>> {
        match value.get_item(key) {
            Ok(item) if !item.is_none() => Ok(Some(item)),
            Ok(_) => Ok(None),
            Err(e) if e.is_instance_of::<pyo3::exceptions::PyKeyError>(value.py()) => Ok(None),
            Err(e) => Err(e),
        }
    };
    let text =
        |key: &str| -> PyResult<Option<String>> { get(key)?.map(|v| v.str().map(|s| s.to_string())).transpose() };
    let number = |key: &str| -> PyResult<Option<f64>> { get(key)?.map(|v| v.extract::<f64>()).transpose() };
    let r#type = text("type")?.or(text("point_type")?);
    Ok(navaid::NavpointRecord {
        code: text("code")?.or(text("name")?).unwrap_or_default().to_uppercase(),
        identifier: text("identifier")?.unwrap_or_default(),
        kind: text("kind")?.unwrap_or_default(),
        name: text("name")?,
        latitude: number("latitude")?.ok_or_else(|| PyValueError::new_err("no latitude"))?,
        longitude: number("longitude")?.ok_or_else(|| PyValueError::new_err("no longitude"))?,
        description: text("description")?,
        frequency: number("frequency")?,
        point_type: text("point_type")?,
        region: text("region")?,
        source: text("source")?.unwrap_or_default(),
        r#type: r#type.as_deref().and_then(PointType::parse),
        channel: text("channel")?,
        status: text("status")?,
        hours: text("hours")?,
        in_service: get("in_service")?.map(|v| v.extract::<bool>()).transpose()?,
        declination: number("declination")?,
        magnetic_variation: number("magnetic_variation")?,
        elevation: number("elevation")?,
        range: number("range")?,
    })
}

/// A point (the best candidate, from an official source: a
/// NavpointRecord or a payload dictionary) completed with the other
/// points of the same code within `within_km` from other sources, the
/// best first, as a dictionary (the keys of a payload are kept):
///
/// - the official source wins on the type, the status and the channel:
///   other official sources fill what it lacks;
/// - an open source (`xplane`) only fills the frequency, and only when the
///   point has neither frequency nor channel; it never changes the type (a
///   DME stays a DME, not a VOR-DME).
///
/// The frequency of a DME or a TACAN is the VHF frequency paired with its
/// channel (`82Y`: 113.55 MHz).
#[pyfunction]
#[pyo3(signature = (candidate, others, within_km=1.0))]
fn completed<'py>(
    py: Python<'py>,
    candidate: &Bound<'py, PyAny>,
    others: &Bound<'py, PyAny>,
    within_km: f64,
) -> PyResult<Bound<'py, PyDict>> {
    let point = navpoint_of(candidate)?;
    let others = others
        .try_iter()?
        .map(|other| navpoint_of(&other?))
        .collect::<PyResult<Vec<_>>>()?;
    let result: NavpointRecord = navaid::completed(&point, &others, within_km).into();
    let out = match candidate.cast::<PyDict>() {
        Ok(d) => d.copy()?,
        Err(_) => PyDict::new(py),
    };
    let fields = result.to_dict(py)?;
    let fields = fields.bind(py).cast::<PyDict>()?;
    for (key, value) in fields.iter() {
        // the fields of the payload, completed (a payload with `type`
        // keeps its own spelling of the type)
        let k: String = key.extract()?;
        let present = out.get_item(&key)?.is_some_and(|v| !v.is_none());
        if !present || k == "frequency" || k == "channel" || k == "in_service" {
            out.set_item(key, value)?;
        }
    }
    Ok(out)
}

/// The VHF frequency (MHz) paired with a DME or TACAN channel (`82Y` →
/// 113.55), after the table of ICAO Annex 10; None for another text.
#[pyfunction]
fn channel_frequency(channel: &str) -> Option<f64> {
    navaid::channel_frequency(channel)
}

/// The DME or TACAN channel paired with a VHF frequency in MHz (113.55 →
/// `82Y`); None for a frequency not in the table.
#[pyfunction]
fn frequency_channel(frequency: f64) -> Option<String> {
    navaid::frequency_channel(frequency)
}

pub fn init(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let m = PyModule::new(py, "navpoints")?;
    m.add_class::<NavpointRecord>()?;
    m.add_class::<AixmNavpointsSource>()?;
    m.add_class::<NasrNavpointsSource>()?;
    m.add_class::<FaaArcgisNavpointsSource>()?;
    m.add_class::<DdrNavpointsSource>()?;
    m.add_class::<AiploaderNavpointsSource>()?;
    m.add_class::<SiaFranceNavpointsSource>()?;
    m.add_function(wrap_pyfunction!(completed, &m)?)?;
    m.add_function(wrap_pyfunction!(channel_frequency, &m)?)?;
    m.add_function(wrap_pyfunction!(frequency_channel, &m)?)?;
    Ok(m)
}
