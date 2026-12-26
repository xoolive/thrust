//! Python bindings for oceanic tracks (NAT).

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

/// Place the named points of tracks (e.g. RESNO) with a source of
/// navigation points: an object with a `resolve_point(code, kind)` method
/// (the sources in thrust.navpoints), or a function returning the
/// candidate positions of a name as (latitude, longitude) pairs, or objects
/// with latitude and longitude attributes.
///
/// When a name has several positions, the nearest to the neighbouring points
/// of the track is kept.
#[pyfunction]
fn resolve_points(py: Python<'_>, tracks: Bound<'_, PyAny>, source: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let json = py.import("json")?;
    let text: String = json.getattr("dumps")?.call1((tracks,))?.extract()?;
    let mut tracks: Vec<OceanicTrack> =
        serde_json::from_str(&text).map_err(|e| PyValueError::new_err(e.to_string()))?;
    let method = source.getattr("resolve_point").ok();
    let mut error: Option<PyErr> = None;
    oceanic::resolve_points(&mut tracks, |name| {
        if error.is_some() {
            return Vec::new();
        }
        let result = match &method {
            Some(method) => method.call1((name, py.None())),
            None => source.call1((name,)),
        };
        let candidates = result.and_then(|items| {
            let mut out = Vec::new();
            for item in items.try_iter()? {
                let item = item?;
                let position = match item.extract::<(f64, f64)>() {
                    Ok(pair) => pair,
                    Err(_) => (
                        item.getattr("latitude")?.extract()?,
                        item.getattr("longitude")?.extract()?,
                    ),
                };
                out.push(position);
            }
            Ok(out)
        });
        candidates.unwrap_or_else(|e| {
            error = Some(e);
            Vec::new()
        })
    });
    if let Some(e) = error {
        return Err(e);
    }
    to_python(py, &tracks)
}

/// Parse the text page of North Atlantic tracks of the FAA
/// (FAA_NAT_TEXT_URL), the fallback of the JSON feed; `year` dates the
/// validity periods.
#[pyfunction]
fn parse_faa_nat_text(py: Python<'_>, text: &str, year: i32) -> PyResult<Py<PyAny>> {
    to_python(py, &oceanic::parse_faa_nat_text(text, year))
}

/// Fetch the current North Atlantic tracks from the FAA with `get` (a
/// function returning the text of a URL): the JSON feed (FAA_NAT_URL), or
/// when it fails or has no tracks, the text page (FAA_NAT_TEXT_URL), dated
/// in `year` (the current year if None). The same fallback as the Rust
/// `fetch_faa_nat`.
#[pyfunction]
#[pyo3(signature = (get, year=None))]
fn fetch_faa_nat_with(py: Python<'_>, get: Bound<'_, PyAny>, year: Option<i32>) -> PyResult<Py<PyAny>> {
    use chrono::Datelike;
    let year = year.unwrap_or_else(|| chrono::Utc::now().year());
    let tracks = oceanic::fetch_faa_nat_with(
        |url| {
            get.call1((url,))
                .and_then(|text| text.extract::<String>())
                .map_err(|e| e.to_string().into())
        },
        year,
    )
    .map_err(|e| pyo3::exceptions::PyOSError::new_err(e.to_string()))?;
    to_python(py, &tracks)
}

pub fn init(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let m = PyModule::new(py, "oceanic")?;
    m.add_function(wrap_pyfunction!(parse_nat, &m)?)?;
    m.add_function(wrap_pyfunction!(parse_faa_nat, &m)?)?;
    m.add_function(wrap_pyfunction!(resolve_points, &m)?)?;
    m.add_function(wrap_pyfunction!(parse_faa_nat_text, &m)?)?;
    m.add_function(wrap_pyfunction!(fetch_faa_nat_with, &m)?)?;
    m.add("FAA_NAT_URL", oceanic::FAA_NAT_URL)?;
    m.add("FAA_NAT_TEXT_URL", oceanic::FAA_NAT_TEXT_URL)?;
    Ok(m)
}
