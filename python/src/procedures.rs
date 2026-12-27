//! The SIDs and STARs of every source, with their legs and the attributes of
//! the legs, resolved with the rules of `thrust::data::procedures` (the same
//! as in the WebAssembly binding).

use pyo3::{exceptions::PyOSError, prelude::*, types::PyDict};
use std::path::PathBuf;
use thrust::data::aiploader::Edition;
use thrust::data::eurocontrol::database::AirwayDatabase;
use thrust::data::eurocontrol::ddr::records::DdrFiles;
use thrust::data::faa::nasr::parse_procedures_from_nasr_zip;
use thrust::data::procedures::{self as core, ProcedureQuery};
use thrust::data::records::edition_records;

fn os_error(e: impl std::fmt::Display) -> PyErr {
    PyOSError::new_err(e.to_string())
}

/// A constraint on the altitude or the speed: `condition` is `at`,
/// `at_or_above` (`lower`), `at_or_below` (`upper`) or `between`; `None`
/// when the text as published (`text`) could not be read. `unit`: `FT`,
/// `FL`, `M`, `KT`, `KMH`. `str()` gives `≥ FL160`, `4000–7000 ft`.
#[pyclass(get_all, frozen)]
#[derive(Debug, Clone)]
pub struct Constraint {
    condition: Option<String>,
    lower: Option<f64>,
    upper: Option<f64>,
    unit: Option<String>,
    text: String,
}

impl From<&core::Constraint> for Constraint {
    fn from(c: &core::Constraint) -> Self {
        Constraint {
            condition: c.condition.clone(),
            lower: c.lower,
            upper: c.upper,
            unit: c.unit.clone(),
            text: c.text.clone(),
        }
    }
}

impl Constraint {
    fn core(&self) -> core::Constraint {
        core::Constraint {
            condition: self.condition.clone(),
            lower: self.lower,
            upper: self.upper,
            unit: self.unit.clone(),
            text: self.text.clone(),
        }
    }
}

#[pymethods]
impl Constraint {
    fn __str__(&self) -> String {
        self.core().to_string()
    }

    fn __repr__(&self) -> String {
        format!("Constraint('{}')", self.core())
    }

    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("condition", &self.condition)?;
        d.set_item("lower", self.lower)?;
        d.set_item("upper", self.upper)?;
        d.set_item("unit", &self.unit)?;
        d.set_item("text", &self.text)?;
        Ok(d.into())
    }
}

/// A leg of a procedure: the point it ends at (`fix`, `fix_kind`,
/// `latitude`, `longitude`; none for a leg ending at an altitude) and its
/// attributes when the source publishes them (in ARINC 424, also the
/// recommended `navaid`, `theta` and `rho`, the `vertical_angle`).
#[pyclass(get_all, frozen)]
#[derive(Debug, Clone)]
pub struct ProcedureLeg {
    sequence: u32,
    path_terminator: Option<String>,
    fix: Option<String>,
    fix_kind: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    altitude: Option<Constraint>,
    speed: Option<Constraint>,
    course: Option<f64>,
    turn: Option<String>,
    fly_over: bool,
    missed: bool,
    navigation: Option<String>,
    distance: Option<f64>,
    center: Option<String>,
    radius: Option<f64>,
    time: Option<f64>,
    remarks: Option<String>,
    navaid: Option<String>,
    theta: Option<f64>,
    rho: Option<f64>,
    vertical_angle: Option<f64>,
}

impl From<&core::ProcedureLeg> for ProcedureLeg {
    fn from(leg: &core::ProcedureLeg) -> Self {
        ProcedureLeg {
            sequence: leg.sequence,
            path_terminator: leg.path_terminator.clone(),
            fix: leg.fix.clone(),
            fix_kind: leg.fix_kind.clone(),
            latitude: leg.latitude,
            longitude: leg.longitude,
            altitude: leg.altitude.as_ref().map(Into::into),
            speed: leg.speed.as_ref().map(Into::into),
            course: leg.course,
            turn: leg.turn.clone(),
            fly_over: leg.fly_over,
            missed: leg.missed,
            navigation: leg.navigation.clone(),
            distance: leg.distance,
            center: leg.center.clone(),
            radius: leg.radius,
            time: leg.time,
            remarks: leg.remarks.clone(),
            navaid: leg.navaid.clone(),
            theta: leg.theta,
            rho: leg.rho,
            vertical_angle: leg.vertical_angle,
        }
    }
}

#[pymethods]
impl ProcedureLeg {
    fn __repr__(&self) -> String {
        let mut parts = vec![format!("{}", self.sequence)];
        if let Some(p) = &self.path_terminator {
            parts.push(p.clone());
        }
        parts.push(self.fix.clone().unwrap_or_else(|| "-".to_string()));
        if let Some(a) = &self.altitude {
            parts.push(format!("altitude {}", a.__str__()));
        }
        if let Some(s) = &self.speed {
            parts.push(format!("speed {}", s.__str__()));
        }
        format!("ProcedureLeg({})", parts.join(" "))
    }

    /// The leg as a dict, the constraints as dicts (`altitude`, `speed`).
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("sequence", self.sequence)?;
        d.set_item("path_terminator", &self.path_terminator)?;
        d.set_item("fix", &self.fix)?;
        d.set_item("fix_kind", &self.fix_kind)?;
        d.set_item("latitude", self.latitude)?;
        d.set_item("longitude", self.longitude)?;
        let constraint = |c: &Option<Constraint>| c.as_ref().map(|c| c.to_dict(py)).transpose();
        d.set_item("altitude", constraint(&self.altitude)?)?;
        d.set_item("speed", constraint(&self.speed)?)?;
        d.set_item("course", self.course)?;
        d.set_item("turn", &self.turn)?;
        d.set_item("fly_over", self.fly_over)?;
        d.set_item("missed", self.missed)?;
        d.set_item("navigation", &self.navigation)?;
        d.set_item("distance", self.distance)?;
        d.set_item("center", &self.center)?;
        d.set_item("radius", self.radius)?;
        d.set_item("time", self.time)?;
        d.set_item("remarks", &self.remarks)?;
        d.set_item("navaid", &self.navaid)?;
        d.set_item("theta", self.theta)?;
        d.set_item("rho", self.rho)?;
        d.set_item("vertical_angle", self.vertical_angle)?;
        Ok(d.into())
    }
}

/// A SID or a STAR (or one variant: for runways, joined with a transition):
/// `kind` (`SID`, `STAR`), `designator` (as published), `database_designator`
/// (of the navigation databases, when it differs), `airport` (ICAO code), `runways`
/// (empty when the source does not publish them), `transition`, `source`,
/// `legs` in the order of flight.
#[pyclass(frozen)]
#[derive(Debug, Clone)]
pub struct ProcedureRecord(pub core::ProcedureRecord);

#[pymethods]
impl ProcedureRecord {
    #[getter]
    fn kind(&self) -> String {
        self.0.kind.clone()
    }
    #[getter]
    fn designator(&self) -> String {
        self.0.designator.clone()
    }
    /// The designator of the navigation databases (`IDKE5Y` for `IDKEX5Y`,
    /// `XAC1A` for `OSHIMA1A`), when it differs from the designator.
    #[getter]
    fn database_designator(&self) -> Option<String> {
        self.0.database_designator.clone()
    }
    #[getter]
    fn airport(&self) -> Option<String> {
        self.0.airport.clone()
    }
    #[getter]
    fn runways(&self) -> Vec<String> {
        self.0.runways.clone()
    }
    #[getter]
    fn transition(&self) -> Option<String> {
        self.0.transition.clone()
    }
    #[getter]
    fn source(&self) -> String {
        self.0.source.clone()
    }
    #[getter]
    fn legs(&self) -> Vec<ProcedureLeg> {
        self.0.legs.iter().map(Into::into).collect()
    }

    /// `BOTPU3T (SID ZBTJ RWY 34L)`
    fn label(&self) -> String {
        self.0.label()
    }

    fn __repr__(&self) -> String {
        format!("ProcedureRecord({}, {} legs)", self.0.label(), self.0.legs.len())
    }

    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("kind", &self.0.kind)?;
        d.set_item("designator", &self.0.designator)?;
        d.set_item("database_designator", &self.0.database_designator)?;
        d.set_item("airport", &self.0.airport)?;
        d.set_item("runways", &self.0.runways)?;
        d.set_item("transition", &self.0.transition)?;
        d.set_item("source", &self.0.source)?;
        let legs = self
            .legs()
            .iter()
            .map(|l| l.to_dict(py))
            .collect::<PyResult<Vec<_>>>()?;
        d.set_item("legs", legs)?;
        Ok(d.into())
    }
}

/// The procedures of a query (see `thrust::data::procedures`), as Python
/// records.
pub(crate) fn resolve(
    records: &[core::ProcedureRecord],
    designator: &str,
    kind: Option<&str>,
    airport: Option<&str>,
    runway: Option<&str>,
    transition: Option<&str>,
) -> Vec<ProcedureRecord> {
    let query = ProcedureQuery {
        designator,
        kind,
        airport,
        runway,
        transition,
    };
    core::resolve_procedures(records, &query)
        .into_iter()
        .map(ProcedureRecord)
        .collect()
}

macro_rules! procedure_methods {
    ($name:ident, { $($constructor:tt)* }) => {
        #[pymethods]
        impl $name {
            $($constructor)*

            /// The procedures of a designator (`BOTPU3T`), of a kind (`SID`,
            /// `STAR`), at an airport, for a runway, joined with a
            /// transition, each when given: all of them (the caller decides
            /// what an ambiguous query means).
            #[pyo3(signature = (designator, kind=None, airport=None, runway=None, transition=None))]
            fn resolve_procedure(
                &self,
                designator: &str,
                kind: Option<&str>,
                airport: Option<&str>,
                runway: Option<&str>,
                transition: Option<&str>,
            ) -> Vec<ProcedureRecord> {
                resolve(&self.procedures, designator, kind, airport, runway, transition)
            }

            /// The procedures (of a kind if given), the transitions apart.
            #[pyo3(signature = (kind=None))]
            fn list_procedures(&self, kind: Option<&str>) -> Vec<ProcedureRecord> {
                self.procedures
                    .iter()
                    .filter(|p| kind.is_none_or(|k| p.kind.eq_ignore_ascii_case(k)))
                    .cloned()
                    .map(ProcedureRecord)
                    .collect()
            }
        }
    };
}

/// The SIDs and STARs of AIXM 5.1 data (EUROCONTROL: their legs with their
/// vertical limits, without runway), in effect at `when` for a folder of
/// archives. The AIP data set of China has none.
#[pyclass]
pub struct AixmProceduresSource {
    procedures: Vec<core::ProcedureRecord>,
}

procedure_methods!(AixmProceduresSource, {
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let source = crate::aixm::open_source(&path, when)?;
        Ok(Self {
            procedures: AirwayDatabase::procedures_of(source.as_ref()).map_err(os_error)?,
        })
    }
});

/// The SIDs and STARs of a DDR data set (a folder or a zip archive): their
/// points only.
#[pyclass]
pub struct DdrProceduresSource {
    procedures: Vec<core::ProcedureRecord>,
}

procedure_methods!(DdrProceduresSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let files = DdrFiles::from_path(&path).map_err(os_error)?;
        Ok(Self {
            procedures: files.procedures().map_err(os_error)?,
        })
    }
});

/// The SIDs and STARs of a NASR subscription file: their points, the
/// airports and runways of their bodies, and their transitions.
#[pyclass]
pub struct NasrProceduresSource {
    procedures: Vec<core::ProcedureRecord>,
}

procedure_methods!(NasrProceduresSource, {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        Ok(Self {
            procedures: parse_procedures_from_nasr_zip(&path).map_err(os_error)?,
        })
    }
});

/// The SIDs and STARs of the archives of aiploader in a folder
/// (`<root>/<region>/<country>/<date>.tar.zst`), in effect at `when`, for one country
/// if given: their legs with all their attributes.
#[pyclass]
pub struct AiploaderProceduresSource {
    procedures: Vec<core::ProcedureRecord>,
}

procedure_methods!(AiploaderProceduresSource, {
    #[new]
    #[pyo3(signature = (root, when=None, country=None))]
    fn new(root: PathBuf, when: Option<&Bound<'_, PyAny>>, country: Option<String>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let editions = thrust::data::aiploader::at_country(&root, when, country.as_deref()).map_err(os_error)?;
        let editions: Vec<&Edition> = editions.iter().collect();
        Ok(Self {
            procedures: edition_records(&editions, "aiploader").procedures,
        })
    }
});

/// The SIDs and STARs of the CIFP of the FAA (`CIFP_YYMMDD.zip`,
/// `FAACIFP18`, or a folder of archives: the one in effect at `when`):
/// their legs with all their attributes, placed on the points of the same
/// file, the runways of their bodies, their transitions.
#[pyclass]
pub struct CifpProceduresSource {
    procedures: Vec<core::ProcedureRecord>,
    #[pyo3(get)]
    airac: Option<String>,
}

procedure_methods!(CifpProceduresSource, {
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let cifp = thrust::data::faa::cifp::open(&path, when).map_err(os_error)?;
        Ok(Self {
            procedures: cifp.procedures(),
            airac: cifp.airac,
        })
    }
});

pub fn init(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let m = PyModule::new(py, "procedures")?;
    m.add_class::<Constraint>()?;
    m.add_class::<ProcedureLeg>()?;
    m.add_class::<ProcedureRecord>()?;
    m.add_class::<AixmProceduresSource>()?;
    m.add_class::<DdrProceduresSource>()?;
    m.add_class::<NasrProceduresSource>()?;
    m.add_class::<AiploaderProceduresSource>()?;
    m.add_class::<CifpProceduresSource>()?;
    Ok(m)
}
