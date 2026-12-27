use pyo3::{exceptions::PyOSError, prelude::*, types::PyDict};
use std::path::PathBuf;
use thrust::data::xplane;

use crate::airways::{resolve_route, routes_of, AirwayRecord};
use crate::navpoints::{filter_points, records, NavpointRecord};
use crate::procedures::{resolve, ProcedureRecord};

/// A navaid of `earth_nav.dat`, with its fields as published: its
/// `row_code` (2 NDB, 3 VOR, 4 ILS, 5 LOC, 6 GS, 7, 8, 9 markers, 12 DME
/// of another navaid, 13 DME alone), its `type` (`NDB`, `VOR`, `ILS`,
/// `LOC`, `GS`, `OM`, `MM`, `IM`, `DME`, `TACAN`), `elevation` (ft),
/// `frequency` (kHz for an NDB, MHz otherwise), `range` (NM), `variation`
/// (the slaved variation of a VOR, the bearing of a localizer…), `ident`,
/// `terminal` and `region` (X-Plane 11 and later), and `name` (the rest of
/// the line).
#[pyclass(get_all)]
#[derive(Debug, Clone)]
pub struct XPlaneNavaid {
    row_code: u16,
    #[pyo3(name = "type")]
    type_: String,
    latitude: f64,
    longitude: f64,
    elevation: f64,
    frequency: f64,
    range: f64,
    variation: f64,
    ident: String,
    terminal: Option<String>,
    region: Option<String>,
    name: String,
}

impl From<&xplane::XPlaneNavaid> for XPlaneNavaid {
    fn from(navaid: &xplane::XPlaneNavaid) -> Self {
        XPlaneNavaid {
            row_code: navaid.row_code,
            type_: navaid.type_name().to_string(),
            latitude: navaid.latitude,
            longitude: navaid.longitude,
            elevation: navaid.elevation,
            frequency: navaid.frequency,
            range: navaid.range,
            variation: navaid.variation,
            ident: navaid.ident.clone(),
            terminal: navaid.terminal.clone(),
            region: navaid.region.clone(),
            name: navaid.name.clone(),
        }
    }
}

#[pymethods]
impl XPlaneNavaid {
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("row_code", self.row_code)?;
        d.set_item("type", &self.type_)?;
        d.set_item("latitude", self.latitude)?;
        d.set_item("longitude", self.longitude)?;
        d.set_item("elevation", self.elevation)?;
        d.set_item("frequency", self.frequency)?;
        d.set_item("range", self.range)?;
        d.set_item("variation", self.variation)?;
        d.set_item("ident", &self.ident)?;
        d.set_item("terminal", &self.terminal)?;
        d.set_item("region", &self.region)?;
        d.set_item("name", &self.name)?;
        Ok(d.into())
    }

    fn __repr__(&self) -> String {
        format!(
            "XPlaneNavaid({:?}, type={:?}, frequency={}, name={:?})",
            self.ident, self.type_, self.frequency, self.name
        )
    }
}

/// The navigation data of X-Plane in a folder or a zip archive (at its
/// root or in one folder, as `xplane11_native_1901.zip`): `earth_fix.dat`,
/// `earth_nav.dat`, `earth_awy.dat`, those there, at least one; the
/// native files of X-Plane 11 and later (with the AIRAC cycle of their
/// header), or the older files bundled with traffic. The procedures of an
/// airport, in `CIFP/<ICAO>.dat` next to them, are read when asked for.
#[pyclass]
pub struct XPlaneNavdata {
    #[pyo3(get)]
    airac: Option<String>,
    data: xplane::XPlaneNavdata,
    navaids: Vec<XPlaneNavaid>,
    points: Vec<NavpointRecord>,
    routes: Vec<AirwayRecord>,
}

impl From<xplane::XPlaneNavdata> for XPlaneNavdata {
    fn from(data: xplane::XPlaneNavdata) -> Self {
        XPlaneNavdata {
            navaids: data.navaids.iter().map(Into::into).collect(),
            points: records(data.navpoints()),
            airac: data.airac.clone(),
            routes: routes_of(data.airways.clone()),
            data,
        }
    }
}

#[pymethods]
impl XPlaneNavdata {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let data = xplane::XPlaneNavdata::open(&path).map_err(|e| PyOSError::new_err(e.to_string()))?;
        Ok(data.into())
    }

    /// The data of the content of the files, each when given.
    #[staticmethod]
    #[pyo3(signature = (fix=None, nav=None, awy=None))]
    fn from_texts(fix: Option<&str>, nav: Option<&str>, awy: Option<&str>) -> Self {
        xplane::XPlaneNavdata::from_texts(fix, nav, awy).into()
    }

    /// The points of this code (and kind: `fix` or `navaid`).
    #[pyo3(signature = (code, kind=None))]
    fn resolve_point(&self, code: String, kind: Option<String>) -> Vec<NavpointRecord> {
        filter_points(&self.points, Some(&code), kind.as_deref())
    }

    /// The fixes, then the navaids (of a kind: `fix` or `navaid`).
    #[pyo3(signature = (kind=None))]
    fn list_points(&self, kind: Option<String>) -> Vec<NavpointRecord> {
        filter_points(&self.points, None, kind.as_deref())
    }

    /// The navaids, with their fields as published.
    fn list_navaids(&self) -> Vec<XPlaneNavaid> {
        self.navaids.clone()
    }

    /// The airways of this name (one record per part).
    fn resolve_airway(&self, name: String) -> Vec<AirwayRecord> {
        resolve_route(&self.routes, &name)
    }

    /// The airways.
    fn list_airways(&self) -> Vec<AirwayRecord> {
        self.routes.clone()
    }

    /// Adds the content of the file of procedures of an airport
    /// (`CIFP/<ICAO>.dat`), read instead of the file.
    fn add_cifp(&mut self, airport: &str, text: &str) {
        self.data.add_cifp(airport, text);
    }

    /// The airports with a file of procedures (`CIFP/<ICAO>.dat`).
    fn cifp_airports(&self) -> Vec<String> {
        self.data.cifp_airports()
    }

    /// The SIDs, STARs and approaches of an airport (from
    /// `CIFP/<ICAO>.dat`, read on first use), the transitions apart (of a
    /// kind if given).
    #[pyo3(signature = (airport, kind=None))]
    fn list_procedures(&self, airport: &str, kind: Option<&str>) -> PyResult<Vec<ProcedureRecord>> {
        let records = self
            .data
            .procedures(airport)
            .map_err(|e| PyOSError::new_err(e.to_string()))?;
        Ok(records
            .iter()
            .filter(|p| kind.is_none_or(|k| p.kind.eq_ignore_ascii_case(k)))
            .cloned()
            .map(ProcedureRecord)
            .collect())
    }

    /// The procedures of a designator (`AFRIC5A` or `AFRI5A`), of a kind
    /// (`SID`, `STAR`, `APPROACH`), at an airport, for a runway, joined with
    /// a transition, each when given: all of them (see `thrust.procedures`).
    /// Without airport, the airports having a procedure of the designator
    /// are found in an index of all the files, built on first use.
    #[pyo3(signature = (designator, airport=None, kind=None, runway=None, transition=None))]
    fn resolve_procedure(
        &self,
        designator: &str,
        airport: Option<&str>,
        kind: Option<&str>,
        runway: Option<&str>,
        transition: Option<&str>,
    ) -> PyResult<Vec<ProcedureRecord>> {
        let error = |e: thrust::error::ThrustError| PyOSError::new_err(e.to_string());
        let records = match airport {
            Some(airport) => self.data.procedures(airport).map_err(error)?.as_ref().clone(),
            None => self.data.procedures_named(designator).map_err(error)?,
        };
        Ok(resolve(&records, designator, kind, airport, runway, transition))
    }

    /// The airports with a procedure of a designator (`AFRIC5A` or
    /// `AFRI5A`).
    fn procedure_airports(&self, designator: &str) -> PyResult<Vec<String>> {
        self.data
            .procedure_airports(designator)
            .map_err(|e| PyOSError::new_err(e.to_string()))
    }
}

pub fn init(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let m = PyModule::new(py, "xplane")?;
    m.add_class::<XPlaneNavaid>()?;
    m.add_class::<XPlaneNavdata>()?;
    Ok(m)
}
