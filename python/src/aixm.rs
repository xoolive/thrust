//! Opening AIXM data for the Python sources.

use std::path::Path;

use chrono::{DateTime, Utc};
use pyo3::exceptions::PyOSError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use thrust::data::core::aixm::{open, AixmSource};
use thrust::data::eaipchina::{ArchiveMetadata, EaipChinaArchive, EaipChinaArchives};

/// Opens AIXM data: a directory of EUROCONTROL zip files, an archive of the
/// AIP data set of China, or a directory of such archives (the archive in
/// effect at `when`, or the latest one).
pub fn open_source(path: &Path, when: Option<DateTime<Utc>>) -> PyResult<Box<dyn AixmSource + Send + Sync>> {
    open(path, when).map_err(|e| PyOSError::new_err(e.to_string()))
}

fn metadata_dict<'py>(py: Python<'py>, metadata: &ArchiveMetadata, path: &Path) -> PyResult<Bound<'py, PyDict>> {
    let d = PyDict::new(py);
    d.set_item("path", path.to_string_lossy().to_string())?;
    d.set_item("airac", metadata.airac.clone())?;
    d.set_item("effective", metadata.effective)?;
    d.set_item("version", metadata.version)?;
    Ok(d)
}

/// The archives of the AIP data set of China at a path (an archive, or a
/// directory of archives), by effective time: AIRAC cycle, effective time,
/// version and path of each.
#[pyfunction]
pub fn aixm_archives(py: Python<'_>, path: std::path::PathBuf) -> PyResult<Vec<Bound<'_, PyDict>>> {
    if path.is_file() {
        let archive = EaipChinaArchive::open(&path).map_err(|e| PyOSError::new_err(e.to_string()))?;
        return Ok(vec![metadata_dict(py, &archive.metadata, &path)?]);
    }
    let archives = EaipChinaArchives::open(&path).map_err(|e| PyOSError::new_err(e.to_string()))?;
    archives
        .list()
        .iter()
        .map(|(metadata, path)| metadata_dict(py, metadata, path))
        .collect()
}
