use pyo3::{exceptions::PyOSError, prelude::*, types::PyDict};
use std::path::PathBuf;
use thrust::data::aiploader::Edition;
use thrust::data::eurocontrol::ddr::records::DdrFiles;
use thrust::data::faa::arcgis::{arcgis_features_to_airspaces, features_values, read_faa_arcgis_folder};
use thrust::data::faa::nasr::parse_airspaces_from_nasr_bytes;
use thrust::data::records::{self, aixm_airspaces, edition_airspaces};

/// A volume of an airspace: its limits in flight levels (`None`: the
/// ground for `lower`, unlimited for `upper`), its polygon as (longitude,
/// latitude); or for an airspace defined by a point only (model flying,
/// parachuting… in France), no polygon but its `point` (longitude,
/// latitude), with a `radius` in metres when published.
#[pyclass(get_all)]
#[derive(Debug, Clone, Default)]
pub struct AirspaceRecord {
    designator: String,
    name: Option<String>,
    type_: Option<String>,
    lower: Option<f64>,
    upper: Option<f64>,
    coordinates: Vec<(f64, f64)>,
    source: String,
    point: Option<(f64, f64)>,
    radius: Option<f64>,
}

#[pymethods]
impl AirspaceRecord {
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("designator", &self.designator)?;
        d.set_item("source", &self.source)?;
        d.set_item("coordinates", &self.coordinates)?;
        if let Some(name) = &self.name {
            d.set_item("name", name)?;
        }
        if let Some(type_) = &self.type_ {
            d.set_item("type", type_)?;
        }
        if let Some(lower) = self.lower {
            d.set_item("lower", lower)?;
        }
        if let Some(upper) = self.upper {
            d.set_item("upper", upper)?;
        }
        if let Some(point) = self.point {
            d.set_item("point", point)?;
        }
        if let Some(radius) = self.radius {
            d.set_item("radius", radius)?;
        }
        Ok(d.into())
    }
}

impl From<records::AirspaceRecord> for AirspaceRecord {
    fn from(a: records::AirspaceRecord) -> Self {
        AirspaceRecord {
            designator: a.designator,
            name: a.name,
            type_: a.type_,
            lower: a.lower,
            upper: a.upper,
            coordinates: a.coordinates,
            source: a.source,
            point: a.point,
            radius: a.radius,
        }
    }
}

/// The records, with the id of their airspace (`SIV TOULOUSE` in
/// aiploader, the `mid` of the SIA; the elementary sector of a collapsed
/// sector of DDR), to look them up by designator, or by id when it is not
/// the elementary sector of a collapsed sector.
fn with_ids(airspaces: Vec<records::AirspaceRecord>) -> Vec<(String, AirspaceRecord)> {
    airspaces
        .into_iter()
        .map(|a| {
            let id = if a.source == "eurocontrol_ddr" {
                a.designator.clone()
            } else {
                a.id.clone().unwrap_or_else(|| a.designator.clone())
            };
            (id, a.into())
        })
        .collect()
}

/// The volumes of the airspaces of this designator, or of this id.
fn resolve_volumes(airspaces: &[(String, AirspaceRecord)], designator: &str) -> Vec<AirspaceRecord> {
    let key = designator.to_uppercase();
    airspaces
        .iter()
        .filter(|(id, a)| a.designator.to_uppercase() == key || id.to_uppercase() == key)
        .map(|(_, a)| a.clone())
        .collect()
}

fn os_error(e: impl std::fmt::Display) -> PyErr {
    PyOSError::new_err(e.to_string())
}

macro_rules! airspace_methods {
    ($name:ident, { $($constructor:tt)* }) => {
        #[pymethods]
        impl $name {
            $($constructor)*

            /// The volumes, one record each.
            fn list_airspaces(&self) -> Vec<AirspaceRecord> {
                self.airspaces.iter().map(|(_, a)| a.clone()).collect()
            }

            /// The volumes of the airspaces of this designator (or id).
            fn resolve_airspace(&self, designator: String) -> Vec<AirspaceRecord> {
                resolve_volumes(&self.airspaces, &designator)
            }
        }
    };
}

/// The airspaces of AIXM 5.1 data (see `AixmAirportsSource`): the volumes
/// with a boundary of the airspaces with a designator (the airspaces of
/// EUROCONTROL, LFBBCTA, are made of others), with limits in flight levels.
#[pyclass]
pub struct AixmAirspacesSource {
    airspaces: Vec<(String, AirspaceRecord)>,
}

airspace_methods!(AixmAirspacesSource, {
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let source = crate::aixm::open_source(&path, crate::airac::when_arg(when)?)?;
        Ok(Self {
            airspaces: with_ids(aixm_airspaces(source.as_ref()).map_err(os_error)?),
        })
    }
});

/// The free route airspaces of AIXM 5.1 data (FRA in the designator, name
/// or type), in effect at `when` for a folder of cycles.
#[pyclass]
pub struct AixmFraAirspacesSource {
    airspaces: Vec<(String, AirspaceRecord)>,
}

airspace_methods!(AixmFraAirspacesSource, {
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let base = AixmAirspacesSource::new(path, when)?;
        let airspaces = base
            .airspaces
            .into_iter()
            .filter(|(_, a)| {
                let d = a.designator.to_uppercase();
                let n = a.name.clone().unwrap_or_default().to_uppercase();
                let t = a.type_.clone().unwrap_or_default().to_uppercase();
                d.contains("FRA") || n.contains("FRA") || t.contains("FRA")
            })
            .collect();
        Ok(Self { airspaces })
    }
});

/// The sectors of a DDR data set (a folder or a zip archive): the
/// elementary sectors (`.are`, `.sls`; type `SECTOR`, named after their
/// polygon), and the collapsed sectors of the `.spc` file (`LFBBRL`,
/// `EDYYUTAX`: their name and type, the layers of the elementary sectors
/// they are made of).
#[pyclass]
pub struct DdrAirspacesSource {
    airspaces: Vec<(String, AirspaceRecord)>,
}

airspace_methods!(DdrAirspacesSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let files = DdrFiles::from_path(&path).map_err(os_error)?;
        Ok(Self {
            airspaces: with_ids(files.sectors().map_err(os_error)?),
        })
    }
});

/// The free route areas of a DDR data set (type `FRA`).
#[pyclass]
pub struct DdrFraAirspacesSource {
    airspaces: Vec<(String, AirspaceRecord)>,
}

airspace_methods!(DdrFraAirspacesSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let files = DdrFiles::from_path(&path).map_err(os_error)?;
        Ok(Self {
            airspaces: with_ids(files.free_route_areas().map_err(os_error)?),
        })
    }
});

/// The airspaces of a NASR subscription file (polygons of 3 points or more).
#[pyclass]
pub struct NasrAirspacesSource {
    airspaces: Vec<(String, AirspaceRecord)>,
}

airspace_methods!(NasrAirspacesSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let bytes = std::fs::read(path).map_err(os_error)?;
        let parsed = parse_airspaces_from_nasr_bytes(&bytes).map_err(os_error)?;
        Ok(Self {
            airspaces: with_ids(parsed.into_iter().filter_map(|a| a.record()).collect()),
        })
    }
});

/// The airspaces of the layers of the FAA ArcGIS Open Data platform in a
/// folder (`faa_class_airspace.json`, `faa_special_use_airspace.json`…).
#[pyclass]
pub struct FaaAirspacesSource {
    airspaces: Vec<(String, AirspaceRecord)>,
}

airspace_methods!(FaaAirspacesSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let data = read_faa_arcgis_folder(&path).map_err(os_error)?;
        let features: Vec<_> = [
            &data.airspace_boundary,
            &data.class_airspace,
            &data.special_use_airspace,
            &data.route_airspace,
            &data.prohibited_airspace,
        ]
        .into_iter()
        .flat_map(|f| features_values(f))
        .collect();
        Ok(Self {
            airspaces: with_ids(arcgis_features_to_airspaces(&features)),
        })
    }
});

/// The airspaces of the archives of aiploader in a folder
/// (`<root>/<region>/<country>/<date>.tar.zst`), in effect at `when` (a datetime, a
/// date or a string; now if None): one record per volume.
#[pyclass]
pub struct AiploaderAirspacesSource {
    airspaces: Vec<(String, AirspaceRecord)>,
}

airspace_methods!(AiploaderAirspacesSource, {
    #[new]
    #[pyo3(signature = (root, when=None, country=None))]
    fn new(root: PathBuf, when: Option<&Bound<'_, PyAny>>, country: Option<String>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let editions = thrust::data::aiploader::airspaces_at(&root, when, country.as_deref()).map_err(os_error)?;
        let editions: Vec<&Edition> = editions.iter().collect();
        Ok(Self {
            airspaces: with_ids(
                editions
                    .iter()
                    .flat_map(|e| edition_airspaces(e, "aiploader"))
                    .collect(),
            ),
        })
    }
});

/// The airspaces of an export of the SIA (France): `path` is the zip file,
/// or a folder of exports (the one in effect at `when`, the latest one if
/// None). One record per volume; the airspaces defined by a point only have
/// their `point` and no polygon.
#[pyclass]
pub struct SiaFranceAirspacesSource {
    airspaces: Vec<(String, AirspaceRecord)>,
}

airspace_methods!(SiaFranceAirspacesSource, {
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let edition = crate::aixm::sia_france_edition(&path, crate::airac::when_arg(when)?)?;
        Ok(Self {
            airspaces: with_ids(edition_airspaces(&edition, thrust::data::sia_france::LABEL)),
        })
    }
});

pub fn init(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let m = PyModule::new(py, "airspaces")?;
    m.add_class::<AirspaceRecord>()?;
    m.add_class::<AiploaderAirspacesSource>()?;
    m.add_class::<SiaFranceAirspacesSource>()?;
    m.add_class::<AixmAirspacesSource>()?;
    m.add_class::<AixmFraAirspacesSource>()?;
    m.add_class::<DdrAirspacesSource>()?;
    m.add_class::<DdrFraAirspacesSource>()?;
    m.add_class::<FaaAirspacesSource>()?;
    m.add_class::<NasrAirspacesSource>()?;
    Ok(m)
}
