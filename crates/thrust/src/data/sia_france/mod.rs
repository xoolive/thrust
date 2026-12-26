//! The export of the database of the SIA (Service de l'Information
//! Aéronautique, France).
//!
//! The SIA publishes for each AIRAC cycle an export of its database,
//! `export_xml_bd_sia_<YYYY-MM-DD>-v<NN>.zip`, free, under the Licence
//! Ouverte (the source and its date are to be mentioned), in the "Produits
//! numériques en libre disposition" of its shop (a free account is needed):
//! <https://www.sia.aviation-civile.gouv.fr/produits-numeriques-en-libre-disposition/les-bases-de-donnees-sia.html>.
//! The zip holds `AIXM4.5_all_FR_OM_<date>.xml` (AIXM 4.5, France and
//! overseas, read here by [`crate::data::core::aixm45`]) and
//! `XML_SIA_<date>.xml` (the format of the SIA, not read).
//!
//! The exports are read as they are downloaded, in a folder
//! ([`SiaFranceExports`]): directly, or one sub-folder per cycle
//! (`<folder>/20261126/export_xml_bd_sia_2026-11-26-v03.zip`). Of several
//! versions of the export of a cycle, the highest one is read.
//!
//! The export gives the aerodromes, designated points, navaids, ATS routes
//! and airspaces (no instrument procedures), as an [`Edition`] of the
//! archives of aiploader (country `france`).

use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, Utc};
use zip::read::ZipArchive;

use crate::data::aiploader::Edition;
use crate::data::airac::{airac_code_from_date, day_start, select, Selected};
use crate::data::core::aixm45::{self, Aixm45};
use crate::data::eurocontrol::database::AirwayDatabase;
use crate::error::ThrustError;

/// The label of the records built from the export of the SIA.
pub const LABEL: &str = "sia_france";

/// The edition of an export, from its name
/// (`export_xml_bd_sia_2026-11-26-v03.zip`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportMetadata {
    pub file_name: String,
    /// The effective date, e.g. 2026-11-26
    pub date: Option<NaiveDate>,
    /// The AIRAC cycle of the effective date, e.g. "2612"
    pub airac: Option<String>,
    /// The version of the export for this cycle (v03: 3)
    pub version: Option<u32>,
}

impl ExportMetadata {
    pub fn from_file_name(file_name: &str) -> Self {
        let lower = file_name.to_lowercase();
        let rest = lower.strip_prefix("export_xml_bd_sia_").unwrap_or_default();
        let date = rest
            .get(..10)
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        let version = rest
            .get(10..)
            .and_then(|v| v.strip_prefix("-v"))
            .and_then(|v| v.strip_suffix(".zip"))
            .and_then(|v| v.parse().ok());
        ExportMetadata {
            file_name: file_name.to_string(),
            date,
            airac: date.map(airac_code_from_date),
            version,
        }
    }

    /// The start of the effective date (UTC).
    pub fn effective(&self) -> Option<DateTime<Utc>> {
        self.date.map(day_start)
    }

    /// Whether a file name is the name of an export.
    pub fn is_export(file_name: &str) -> bool {
        let metadata = Self::from_file_name(file_name);
        metadata.date.is_some() && file_name.to_lowercase().ends_with(".zip")
    }
}

#[derive(Debug, Clone)]
enum Content {
    File(PathBuf),
    Bytes(Arc<Vec<u8>>),
}

/// An export of the database of the SIA.
#[derive(Debug, Clone)]
pub struct SiaFranceExport {
    content: Content,
    /// The AIXM 4.5 document, in the zip
    member: String,
    pub metadata: ExportMetadata,
}

/// The AIXM 4.5 document of an export.
fn member<R: Read + Seek>(archive: R) -> Result<String, ThrustError> {
    let mut archive = ZipArchive::new(archive)?;
    for i in 0..archive.len() {
        let name = archive.by_index(i)?.name()?.to_string();
        let file = name.rsplit('/').next().unwrap_or_default().to_lowercase();
        if file.starts_with("aixm4.5") && file.ends_with(".xml") {
            return Ok(name);
        }
    }
    Err(ThrustError::InvalidData(
        "no AIXM 4.5 data set in the export".to_string(),
    ))
}

/// The type of an airspace of the export, as in the eAIP: `SIV` for the
/// flight information sectors, `DELEGATION` for the delegations of ATS, the
/// local type of the other airspaces `RAS` and `D-OTHER` (`LTA`, `RMZ`,
/// `TMZ`, `AER`, `PJE`…), else the type (`TMA`, `CTR`, `R`…).
pub fn kind(code: &str, local: Option<&str>) -> String {
    match (code, local) {
        ("RAS", Some("FLIGHT INFORMATION SECTOR")) => "SIV".to_string(),
        ("RAS", Some("DLG-ATS")) => "DELEGATION".to_string(),
        ("RAS" | "D-OTHER", Some(local)) => local.to_string(),
        (code, _) => code.to_string(),
    }
}

impl SiaFranceExport {
    /// Opens an export (a zip file).
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, ThrustError> {
        let path = path.as_ref();
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let file = File::open(path).map_err(|e| ThrustError::FileNotFound(format!("{}: {e}", path.display())))?;
        Ok(SiaFranceExport {
            member: member(BufReader::new(file))?,
            content: Content::File(path.to_path_buf()),
            metadata: ExportMetadata::from_file_name(&file_name),
        })
    }

    /// Opens an export from its content (and its file name, for its date).
    pub fn from_bytes(file_name: &str, bytes: Vec<u8>) -> Result<Self, ThrustError> {
        Ok(SiaFranceExport {
            member: member(Cursor::new(&bytes))?,
            content: Content::Bytes(Arc::new(bytes)),
            metadata: ExportMetadata::from_file_name(file_name),
        })
    }

    /// The features of the AIXM 4.5 data set.
    pub fn read(&self) -> Result<Aixm45, ThrustError> {
        fn from<R: Read + Seek>(archive: R, name: &str) -> Result<Aixm45, ThrustError> {
            let mut archive = ZipArchive::new(archive)?;
            let entry = archive.by_name(name)?;
            aixm45::read(BufReader::with_capacity(1 << 16, entry))
        }
        match &self.content {
            Content::File(path) => from(BufReader::new(File::open(path)?), &self.member),
            Content::Bytes(bytes) => from(Cursor::new(bytes.as_slice()), &self.member),
        }
    }

    /// The aerodromes, points, navaids, ATS routes and airspaces of the
    /// export, as an edition of aiploader (country `france`; its effective
    /// date is the one of the data set, else the one of the file name).
    pub fn edition(&self) -> Result<Edition, ThrustError> {
        let mut data = self.read()?;
        if data.effective.is_none() {
            data.effective = self.metadata.date.map(|d| d.to_string());
        }
        Ok(data.edition("france", &kind))
    }
}

/// The exports of the SIA in a folder, by effective date and version.
#[derive(Debug, Clone, Default)]
pub struct SiaFranceExports {
    exports: Vec<(ExportMetadata, PathBuf)>,
}

impl SiaFranceExports {
    /// Lists the exports of a folder (`export_xml_bd_sia_*.zip`), in it or
    /// in its sub-folders (`<folder>/20261126/`), by effective date, then
    /// version.
    pub fn open<P: AsRef<Path>>(folder: P) -> Result<Self, ThrustError> {
        let folder = folder.as_ref();
        let mut exports = Vec::new();
        let entries =
            std::fs::read_dir(folder).map_err(|e| ThrustError::FileNotFound(format!("{}: {e}", folder.display())))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let files: Vec<PathBuf> = if path.is_dir() {
                std::fs::read_dir(&path)?.flatten().map(|e| e.path()).collect()
            } else {
                vec![path]
            };
            for file in files {
                let name = file.file_name().map(|n| n.to_string_lossy().to_string());
                if let Some(name) = name.filter(|n| ExportMetadata::is_export(n) && file.is_file()) {
                    exports.push((ExportMetadata::from_file_name(&name), file));
                }
            }
        }
        exports.sort_by_key(|(m, _)| (m.date, m.version));
        Ok(SiaFranceExports { exports })
    }

    pub fn is_empty(&self) -> bool {
        self.exports.is_empty()
    }

    /// The exports, by effective date and version.
    pub fn list(&self) -> &[(ExportMetadata, PathBuf)] {
        &self.exports
    }

    /// The export in effect at a time (the latest one if `None`): see
    /// [`crate::data::airac::select`].
    pub fn select(&self, when: Option<DateTime<Utc>>) -> Option<Selected<'_, (ExportMetadata, PathBuf)>> {
        select(&self.exports, when, |(m, _)| m.effective())
    }

    /// The export in effect at a time: the latest effective date before it,
    /// in its highest version (before them all, the earliest one).
    pub fn at(&self, when: DateTime<Utc>) -> Result<SiaFranceExport, ThrustError> {
        self.open_selected(Some(when))
    }

    /// The latest export (effective date, then version).
    pub fn latest(&self) -> Result<SiaFranceExport, ThrustError> {
        self.open_selected(None)
    }

    fn open_selected(&self, when: Option<DateTime<Utc>>) -> Result<SiaFranceExport, ThrustError> {
        let selected = self
            .select(when)
            .ok_or_else(|| ThrustError::FileNotFound("no export of the SIA (export_xml_bd_sia_*.zip)".to_string()))?;
        SiaFranceExport::open(&selected.entry.1)
    }
}

/// Opens an export: `path` itself (a zip file), or in a folder of exports,
/// the one in effect at `when` (the latest one if `None`).
pub fn open(path: &Path, when: Option<DateTime<Utc>>) -> Result<SiaFranceExport, ThrustError> {
    if path.is_file() {
        return SiaFranceExport::open(path);
    }
    let exports = SiaFranceExports::open(path)?;
    match when {
        Some(when) => exports.at(when),
        None => exports.latest(),
    }
}

impl AirwayDatabase {
    /// The database of an export of the SIA: a zip file, or in a folder of
    /// exports, the one in effect at `when` (the latest one if `None`).
    pub fn from_sia_france(path: &Path, when: Option<DateTime<Utc>>) -> Result<Self, ThrustError> {
        let edition = open(path, when)?.edition()?;
        let mut database = AirwayDatabase::default();
        database.add_edition(&edition);
        Ok(database)
    }
}

#[cfg(test)]
mod tests;
