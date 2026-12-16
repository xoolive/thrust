//! Python bindings for oceanic tracks (NAT, PACOTS).

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use thrust::data::oceanic::{self, OceanicTrack};

fn to_python(py: Python<'_>, tracks: &[OceanicTrack]) -> PyResult<Py<PyAny>> {
    let json = serde_json::to_string(tracks).map_err(|e| PyValueError::new_err(e.to_string()))?;
    let loads = py.import("json")?.getattr("loads")?;
    Ok(loads.call1((json,))?.unbind())
}

/// Parse a North Atlantic track message (one or several parts).
///
/// The year dates the validity period, which is not in the message.
#[pyfunction]
fn parse_nat(py: Python<'_>, text: &str, year: i32) -> PyResult<Py<PyAny>> {
    to_python(py, &oceanic::parse_nat(text, year))
}

/// Parse the public FAA feed of North Atlantic tracks (nat.json).
#[pyfunction]
fn parse_faa_nat(py: Python<'_>, json: &str) -> PyResult<Py<PyAny>> {
    let tracks = oceanic::parse_faa_nat(json).map_err(|e| PyValueError::new_err(e.to_string()))?;
    to_python(py, &tracks)
}

/// Parse a Pacific track message: Oakland TDM or Fukuoka FLEX ROUTE blocks.
#[pyfunction]
#[pyo3(signature = (text, valid_from=None, valid_to=None))]
fn parse_pacots(py: Python<'_>, text: &str, valid_from: Option<&str>, valid_to: Option<&str>) -> PyResult<Py<PyAny>> {
    to_python(py, &oceanic::parse_pacots(text, valid_from, valid_to))
}

/// Parse a response of the FAA NOTAM Management Service API (GeoJSON).
#[pyfunction]
fn parse_nms_notams(py: Python<'_>, json: &str) -> PyResult<Py<PyAny>> {
    let tracks = oceanic::parse_nms_notams(json).map_err(|e| PyValueError::new_err(e.to_string()))?;
    to_python(py, &tracks)
}

pub fn init(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let m = PyModule::new(py, "oceanic")?;
    m.add_function(wrap_pyfunction!(parse_nat, &m)?)?;
    m.add_function(wrap_pyfunction!(parse_faa_nat, &m)?)?;
    m.add_function(wrap_pyfunction!(parse_pacots, &m)?)?;
    m.add_function(wrap_pyfunction!(parse_nms_notams, &m)?)?;
    m.add("FAA_NAT_URL", oceanic::FAA_NAT_URL)?;
    Ok(m)
}
