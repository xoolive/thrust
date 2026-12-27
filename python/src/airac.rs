use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, Utc};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use thrust::data::airac::{
    airac_code_from_date as rs_airac_code_from_date, airac_interval as rs_airac_interval, day_start,
    effective_date_from_airac_code as rs_effective_date_from_airac_code,
};

fn parse_date(date: &str) -> Result<NaiveDate, PyErr> {
    NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map_err(|e| PyValueError::new_err(format!("invalid date '{date}': {e}")))
}

/// A date given to a source (`when`), as a UTC time: a `datetime` (naive:
/// UTC; a pandas `Timestamp` too), a `date` (its start), or a string
/// (`2026-12-01`, `2026-12-01T12:00:00Z`, `2026-12-01 12:00`).
pub fn when_arg(when: Option<&Bound<'_, PyAny>>) -> PyResult<Option<DateTime<Utc>>> {
    let Some(when) = when.filter(|w| !w.is_none()) else {
        return Ok(None);
    };
    if let Ok(text) = when.extract::<String>() {
        return parse_when(&text).map(Some);
    }
    if let Ok(time) = when.extract::<DateTime<FixedOffset>>() {
        return Ok(Some(time.with_timezone(&Utc)));
    }
    if let Ok(time) = when.extract::<NaiveDateTime>() {
        return Ok(Some(time.and_utc()));
    }
    if let Ok(date) = when.extract::<NaiveDate>() {
        return Ok(Some(day_start(date)));
    }
    Err(PyValueError::new_err(format!(
        "when: a datetime, a date or a string expected, not {}",
        when.get_type().name()?
    )))
}

fn parse_when(text: &str) -> PyResult<DateTime<Utc>> {
    let text = text.trim();
    if let Ok(time) = DateTime::parse_from_rfc3339(text) {
        return Ok(time.with_timezone(&Utc));
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(time) = NaiveDateTime::parse_from_str(text, format) {
            return Ok(time.and_utc());
        }
    }
    parse_date(text.get(..10).unwrap_or(text)).map(day_start)
}

#[pyfunction]
fn airac_code_from_date(date: String) -> PyResult<String> {
    let parsed = parse_date(&date)?;
    Ok(rs_airac_code_from_date(parsed))
}

#[pyfunction]
fn effective_date_from_airac_code(airac_code: String) -> PyResult<String> {
    let date = rs_effective_date_from_airac_code(&airac_code).map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok(date.format("%Y-%m-%d").to_string())
}

#[pyfunction]
fn airac_interval(airac_code: String) -> PyResult<(String, String)> {
    let (begin, end) = rs_airac_interval(&airac_code).map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok((begin.format("%Y-%m-%d").to_string(), end.format("%Y-%m-%d").to_string()))
}

pub fn init(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let m = PyModule::new(py, "airac")?;
    m.add_function(wrap_pyfunction!(airac_code_from_date, &m)?)?;
    m.add_function(wrap_pyfunction!(effective_date_from_airac_code, &m)?)?;
    m.add_function(wrap_pyfunction!(airac_interval, &m)?)?;
    m.add_function(wrap_pyfunction!(crate::aixm::aixm_archives, &m)?)?;
    m.add_function(wrap_pyfunction!(crate::aixm::sia_france_exports, &m)?)?;
    m.add_class::<crate::sources::AiracSources>()?;
    Ok(m)
}
