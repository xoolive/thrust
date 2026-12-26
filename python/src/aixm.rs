//! Opening AIXM data for the Python sources.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use pyo3::exceptions::PyOSError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use thrust::data::aiploader::Edition;
use thrust::data::core::aixm51::{open, AixmSource};
use thrust::data::eaipchina::{ArchiveMetadata, EaipChinaArchive, EaipChinaArchives};
use thrust::data::sia_france::{ExportMetadata, SiaFranceExport, SiaFranceExports};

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
pub fn aixm_archives(py: Python<'_>, path: PathBuf) -> PyResult<Vec<Bound<'_, PyDict>>> {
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

type Cached = (PathBuf, Option<std::time::SystemTime>, Arc<Edition>);

/// The editions of the exports of the SIA read last (the four sources of an
/// export read it once).
static SIA_FRANCE: Mutex<Vec<Cached>> = Mutex::new(Vec::new());

/// The edition of an export of the SIA: `path` itself (a zip file), or in a
/// folder of exports, the one in effect at `when` (the latest one if None).
pub fn sia_france_edition(path: &Path, when: Option<DateTime<Utc>>) -> PyResult<Arc<Edition>> {
    let error = |e: thrust::error::ThrustError| PyOSError::new_err(e.to_string());
    let file = if path.is_file() {
        path.to_path_buf()
    } else {
        let exports = SiaFranceExports::open(path).map_err(error)?;
        let selected = exports.select(when).ok_or_else(|| {
            PyOSError::new_err(format!(
                "no export of the SIA (export_xml_bd_sia_*.zip) in {}",
                path.display()
            ))
        })?;
        selected.entry.1.clone()
    };
    let modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    let mut cache = SIA_FRANCE.lock().map_err(|e| PyOSError::new_err(e.to_string()))?;
    if let Some((_, _, edition)) = cache.iter().find(|(p, m, _)| *p == file && *m == modified) {
        return Ok(edition.clone());
    }
    let edition = Arc::new(SiaFranceExport::open(&file).and_then(|e| e.edition()).map_err(error)?);
    cache.push((file, modified, edition.clone()));
    if cache.len() > 2 {
        cache.remove(0);
    }
    Ok(edition)
}

/// The exports of the SIA at a path (an export, or a folder of exports, in
/// it or in its sub-folders), by effective date and version: AIRAC cycle,
/// effective time, version and path of each.
#[pyfunction]
pub fn sia_france_exports(py: Python<'_>, path: PathBuf) -> PyResult<Vec<Bound<'_, PyDict>>> {
    let list = if path.is_file() {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        vec![(ExportMetadata::from_file_name(&name), path)]
    } else {
        SiaFranceExports::open(&path)
            .map_err(|e| PyOSError::new_err(e.to_string()))?
            .list()
            .to_vec()
    };
    list.iter()
        .map(|(metadata, path)| {
            let d = PyDict::new(py);
            d.set_item("path", path.to_string_lossy().to_string())?;
            d.set_item("airac", metadata.airac.clone())?;
            d.set_item("effective", metadata.effective())?;
            d.set_item("version", metadata.version)?;
            Ok(d)
        })
        .collect()
}
