//! The AIP data set of China (AIXM 5.1.1).
//!
//! Since AIRAC cycle 2601 (trial operation, AIC 02/2026), the AIS of China
//! publishes on <https://www.eaipchina.cn/dataset> (for registered users) a
//! zip archive per AIRAC cycle, e.g.
//! `CN_AIP-DS_EFF202611251600_AIRAC2612_V0.zip`. The archive holds one AIXM
//! 5.1.1 document per feature type, as a baseline
//! (`Baseline/CN_AIP-DS_Route_BASELINE_EFF202611251600_AIRAC_V0.xml`) and as
//! a difference with the previous cycle (`Difference/..._DIFF-BL_...xml`),
//! with a checksum file: aerodromes, airspaces, designated points, navaids,
//! routes and route segments, runways, units (no instrument procedures).
//!
//! The archives are read as they are downloaded. The feature type of each
//! document is read in its content; the documents of differences are left
//! aside (they also use the BASELINE interpretation, so they are told apart
//! by their path).

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, NaiveDateTime, Utc};
use zip::read::ZipArchive;

use crate::data::core::aixm51::{document_feature, AixmSource};
use crate::error::ThrustError;

/// The label of the records built from the AIP data set of China.
pub const LABEL: &str = "eaipchina_aixm";

/// The cycle of an archive, from its name
/// (`CN_AIP-DS_EFF202611251600_AIRAC2612_V0.zip`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveMetadata {
    pub file_name: String,
    /// The AIRAC cycle, e.g. "2612"
    pub airac: Option<String>,
    /// The effective time, e.g. 2026-11-25T16:00:00Z
    pub effective: Option<DateTime<Utc>>,
    /// The version of the data set for this cycle (V0, V1, ...)
    pub version: Option<u32>,
}

impl ArchiveMetadata {
    pub fn from_file_name(file_name: &str) -> Self {
        let digits_after = |key: &str, n: usize| {
            file_name.find(key).and_then(|i| {
                let digits: String = file_name[i + key.len()..].chars().take(n).collect();
                (digits.len() == n && digits.chars().all(|c| c.is_ascii_digit())).then_some(digits)
            })
        };
        let effective = digits_after("_EFF", 12)
            .and_then(|d| NaiveDateTime::parse_from_str(&d, "%Y%m%d%H%M").ok())
            .map(|t| t.and_utc());
        let version = file_name.rfind("_V").and_then(|i| {
            let digits: String = file_name[i + 2..].chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse().ok()
        });
        ArchiveMetadata {
            file_name: file_name.to_string(),
            airac: digits_after("_AIRAC", 4),
            effective,
            version,
        }
    }

    /// Whether a file name is the name of an archive of the data set.
    pub fn is_archive(file_name: &str) -> bool {
        file_name.starts_with("CN_AIP-DS_") && file_name.to_lowercase().ends_with(".zip")
    }
}

#[derive(Debug, Clone)]
enum Content {
    File(PathBuf),
    Bytes(Arc<Vec<u8>>),
}

/// An archive of the AIP data set of China.
#[derive(Debug, Clone)]
pub struct EaipChinaArchive {
    content: Content,
    /// The name of the baseline document of each feature type, in the archive
    entries: HashMap<String, String>,
    pub metadata: ArchiveMetadata,
}

impl EaipChinaArchive {
    /// Opens an archive file.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, ThrustError> {
        let path = path.as_ref();
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let entries = index(File::open(path)?)?;
        Ok(EaipChinaArchive {
            content: Content::File(path.to_path_buf()),
            entries,
            metadata: ArchiveMetadata::from_file_name(&file_name),
        })
    }

    /// Opens an archive from its content (and its file name, for its cycle).
    pub fn from_bytes(file_name: &str, bytes: Vec<u8>) -> Result<Self, ThrustError> {
        let entries = index(Cursor::new(&bytes))?;
        Ok(EaipChinaArchive {
            content: Content::Bytes(Arc::new(bytes)),
            entries,
            metadata: ArchiveMetadata::from_file_name(file_name),
        })
    }

    /// The feature types of the archive.
    pub fn features(&self) -> Vec<String> {
        let mut features: Vec<String> = self.entries.keys().cloned().collect();
        features.sort();
        features
    }

    fn read_entry<R: Read + Seek>(
        archive: R,
        name: &str,
        f: &mut dyn FnMut(&mut dyn BufRead) -> Result<(), ThrustError>,
    ) -> Result<(), ThrustError> {
        let mut archive = ZipArchive::new(archive)?;
        let entry = archive.by_name(name)?;
        let mut reader = BufReader::new(entry);
        // bound so that the reader is dropped before the archive
        #[allow(clippy::let_and_return)]
        let result = f(&mut reader);
        result
    }
}

/// Whether an entry of an archive is a document of differences.
fn is_difference(name: &str) -> bool {
    name.split('/').any(|part| part.eq_ignore_ascii_case("Difference")) || name.contains("_DIFF")
}

/// The feature type in the name of a document
/// (`Baseline/CN_AIP-DS_Route_BASELINE_EFF202611251600_AIRAC_V0.xml`).
fn feature_from_name(name: &str) -> Option<String> {
    let file_name = name.rsplit('/').next()?;
    let rest = file_name.strip_prefix("CN_AIP-DS_")?;
    let feature = &rest[..rest.find("_BASELINE")?];
    (!feature.is_empty() && feature.chars().all(|c| c.is_ascii_alphanumeric())).then(|| feature.to_string())
}

/// The baseline document of each feature type in an archive.
fn index<R: Read + Seek>(archive: R) -> Result<HashMap<String, String>, ThrustError> {
    let mut archive = ZipArchive::new(archive)?;
    let mut entries = HashMap::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let name = entry.name()?.to_string();
        if !name.to_lowercase().ends_with(".xml") || is_difference(&name) || entry.size() == 0 {
            continue;
        }
        // the type of the first feature, or the name of a document without
        // features; other files (e.g. the checksum file) are left aside
        let Some(feature) = document_feature(BufReader::new(entry)).or_else(|| feature_from_name(&name)) else {
            continue;
        };
        if let Some(previous) = entries.insert(feature.clone(), name.clone()) {
            return Err(ThrustError::InvalidData(format!(
                "two baseline documents of {feature} features: {previous} and {name}"
            )));
        }
    }
    Ok(entries)
}

impl AixmSource for EaipChinaArchive {
    fn has(&self, feature: &str) -> bool {
        self.entries.contains_key(feature)
    }

    fn read(
        &self,
        feature: &str,
        f: &mut dyn FnMut(&mut dyn BufRead) -> Result<(), ThrustError>,
    ) -> Result<(), ThrustError> {
        let Some(name) = self.entries.get(feature) else {
            return Ok(());
        };
        match &self.content {
            Content::File(path) => Self::read_entry(File::open(path)?, name, f),
            Content::Bytes(bytes) => Self::read_entry(Cursor::new(bytes.as_slice()), name, f),
        }
    }

    fn label(&self) -> &str {
        LABEL
    }
}

/// The archives of the AIP data set of China in a directory (e.g. the
/// directory where they are downloaded).
#[derive(Debug, Clone, Default)]
pub struct EaipChinaArchives {
    archives: Vec<(ArchiveMetadata, PathBuf)>,
}

impl EaipChinaArchives {
    /// Lists the archives of a directory (`CN_AIP-DS_*.zip`), by effective time.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, ThrustError> {
        let mut archives = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let path = entry?.path();
            let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_string()) else {
                continue;
            };
            if path.is_file() && ArchiveMetadata::is_archive(&name) {
                archives.push((ArchiveMetadata::from_file_name(&name), path));
            }
        }
        archives.sort_by_key(|a| (a.0.effective, a.0.version));
        Ok(EaipChinaArchives { archives })
    }

    pub fn is_empty(&self) -> bool {
        self.archives.is_empty()
    }

    /// The archives, by effective time and version.
    pub fn list(&self) -> Vec<(ArchiveMetadata, PathBuf)> {
        self.archives.clone()
    }

    /// The archive in effect at a time: the latest effective time before it,
    /// in its latest version; before them all, the earliest one (see
    /// [`crate::data::airac::select`]).
    pub fn at(&self, when: DateTime<Utc>) -> Result<EaipChinaArchive, ThrustError> {
        crate::data::airac::select(&self.archives, Some(when), |(metadata, _)| metadata.effective)
            .ok_or_else(|| ThrustError::InvalidData("no AIP data set of China".to_string()))
            .and_then(|selected| EaipChinaArchive::open(&selected.entry.1))
    }

    /// The latest archive (effective time, then version).
    pub fn latest(&self) -> Result<EaipChinaArchive, ThrustError> {
        self.archives
            .last()
            .ok_or_else(|| ThrustError::InvalidData("no AIP data set of China".to_string()))
            .and_then(|(_, path)| EaipChinaArchive::open(path))
    }
}

#[cfg(test)]
mod tests;
