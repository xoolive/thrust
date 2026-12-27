//! AIXM data as published by EUROCONTROL: a directory of zip files, one per
//! feature type (`AirportHeliport.BASELINE.zip`, `Route.BASELINE.zip`, ...),
//! each holding the baseline document of its features (an entry whose name
//! ends with `.BASELINE`).
//!
//! The features are parsed by [`crate::data::core::aixm51`]; this module only
//! finds the documents. The parsers are provided under an open source license
//! and can be used to read and process AIXM XML data files provided by
//! EUROCONTROL B2B services under a specific license agreement.
//!
//! The submodules re-export the features of [`crate::data::core::aixm51`],
//! with the functions parsing a zip file of each type.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Read, Seek};
use std::path::{Path, PathBuf};

use zip::read::ZipArchive;

use crate::data::core::aixm51::{parse_features, AixmFeature as Feature};
pub use crate::data::core::aixm51::{AixmFeature, AixmSource};
use crate::error::ThrustError;

/// The label of the records built from EUROCONTROL data.
pub const LABEL: &str = "eurocontrol_aixm";

/// A directory of zip files, one per feature type (`Route.BASELINE.zip`).
#[derive(Debug, Clone)]
pub struct EurocontrolAixm {
    path: PathBuf,
    label: &'static str,
}

impl EurocontrolAixm {
    pub fn new<P: AsRef<Path>>(path: P) -> Self {
        Self::with_label(path, LABEL)
    }

    /// The same layout from another provider (`open_aixm`: the AIXM data
    /// sets some countries publish), its records labelled so.
    pub fn with_label<P: AsRef<Path>>(path: P, label: &'static str) -> Self {
        EurocontrolAixm {
            path: path.as_ref().to_path_buf(),
            label,
        }
    }

    /// Whether a directory looks like EUROCONTROL AIXM data.
    pub fn is_folder<P: AsRef<Path>>(path: P) -> bool {
        path.as_ref().join("AirportHeliport.BASELINE.zip").exists() || path.as_ref().join("Route.BASELINE.zip").exists()
    }

    fn file(&self, feature: &str) -> PathBuf {
        self.path.join(format!("{feature}.BASELINE.zip"))
    }
}

impl AixmSource for EurocontrolAixm {
    fn has(&self, feature: &str) -> bool {
        self.file(feature).exists()
    }

    fn read(
        &self,
        feature: &str,
        f: &mut dyn FnMut(&mut dyn BufRead) -> Result<(), ThrustError>,
    ) -> Result<(), ThrustError> {
        // a missing file is an error, as before (use `has` for optional features)
        read_baseline_entries(File::open(self.file(feature))?, f)
    }

    fn label(&self) -> &str {
        self.label
    }
}

/// The zip files of a directory, as bytes, by file name (`Route.BASELINE.zip`).
#[derive(Debug, Clone, Default)]
pub struct EurocontrolAixmBytes {
    pub files: HashMap<String, Vec<u8>>,
}

impl AixmSource for EurocontrolAixmBytes {
    fn has(&self, feature: &str) -> bool {
        self.files.contains_key(&format!("{feature}.BASELINE.zip"))
    }

    fn read(
        &self,
        feature: &str,
        f: &mut dyn FnMut(&mut dyn BufRead) -> Result<(), ThrustError>,
    ) -> Result<(), ThrustError> {
        let name = format!("{feature}.BASELINE.zip");
        let bytes = self
            .files
            .get(&name)
            .ok_or_else(|| ThrustError::MissingField(format!("missing AIXM file '{name}' in dataset payload")))?;
        read_baseline_entries(Cursor::new(bytes), f)
    }

    fn label(&self) -> &str {
        LABEL
    }
}

/// A single zip file of features of one type, whatever its name.
struct ZipFile<'a>(&'a Path);

impl AixmSource for ZipFile<'_> {
    fn has(&self, _feature: &str) -> bool {
        self.0.exists()
    }

    fn read(
        &self,
        _feature: &str,
        f: &mut dyn FnMut(&mut dyn BufRead) -> Result<(), ThrustError>,
    ) -> Result<(), ThrustError> {
        read_baseline_entries(File::open(self.0)?, f)
    }

    fn label(&self) -> &str {
        LABEL
    }
}

/// Calls `f` on each non-empty entry of a zip archive whose name ends with
/// `.BASELINE`.
fn read_baseline_entries<R: Read + Seek>(
    archive: R,
    f: &mut dyn FnMut(&mut dyn BufRead) -> Result<(), ThrustError>,
) -> Result<(), ThrustError> {
    let mut archive = ZipArchive::new(archive)?;
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        if !entry.name()?.ends_with(".BASELINE") || entry.size() == 0 {
            continue;
        }
        f(&mut BufReader::new(entry))?;
    }
    Ok(())
}

/// Parses the features of a zip file holding features of one type.
fn parse_zip_file<T: Feature, P: AsRef<Path>>(path: P) -> Result<HashMap<String, T>, ThrustError> {
    parse_features(&ZipFile(path.as_ref()))
}

macro_rules! feature_module {
    ($module:ident, $feature:ident, $function:ident) => {
        pub mod $module {
            //! Re-exports [`crate::data::core::aixm51`], with the parser of a zip file.
            pub use crate::data::core::aixm51::$module::*;
            use crate::error::ThrustError;
            use std::collections::HashMap;
            use std::path::Path;

            /// Parses the features of a zip file (e.g. `Route.BASELINE.zip`).
            pub fn $function<P: AsRef<Path>>(path: P) -> Result<HashMap<String, $feature>, ThrustError> {
                super::parse_zip_file(path)
            }
        }
    };
}

feature_module!(airport_heliport, AirportHeliport, parse_airport_heliport_zip_file);
feature_module!(arrival_leg, ArrivalLeg, parse_arrival_leg_zip_file);
feature_module!(departure_leg, DepartureLeg, parse_departure_leg_zip_file);
feature_module!(designated_point, DesignatedPoint, parse_designated_point_zip_file);
feature_module!(navaid, Navaid, parse_navaid_zip_file);
feature_module!(route, Route, parse_route_zip_file);
feature_module!(route_segment, RouteSegment, parse_route_segment_zip_file);
feature_module!(
    standard_instrument_arrival,
    StandardInstrumentArrival,
    parse_standard_instrument_arrival_zip_file
);
feature_module!(
    standard_instrument_departure,
    StandardInstrumentDeparture,
    parse_standard_instrument_departure_zip_file
);

pub mod airspace {
    //! Re-exports [`crate::data::core::aixm51::airspace`], with the parser of a zip file.
    pub use crate::data::core::aixm51::airspace::*;
    use crate::error::ThrustError;
    use std::collections::HashMap;
    use std::path::Path;

    /// Parses the airspaces of `Airspace.BASELINE.zip` (references to points
    /// are not resolved: use [`parse_airspaces`] with a whole directory).
    pub fn parse_airspace_zip_file<P: AsRef<Path>>(path: P) -> Result<HashMap<String, Airspace>, ThrustError> {
        super::parse_zip_file(path)
    }
}

pub mod dataset {
    //! Re-exports [`crate::data::core::aixm51::dataset`], for EUROCONTROL directories.
    pub use crate::data::core::aixm51::dataset::*;
    use crate::error::ThrustError;
    use std::collections::HashMap;
    use std::path::Path;

    use super::{EurocontrolAixm, EurocontrolAixmBytes};

    /// The data set of a directory of EUROCONTROL zip files.
    pub fn parse_aixm_folder_path<P: AsRef<Path>>(path: P) -> Result<AixmDataset, ThrustError> {
        parse_aixm_dataset(&EurocontrolAixm::new(path))
    }

    /// The data set of EUROCONTROL zip files, as bytes, by file name.
    pub fn parse_aixm_folder_bytes(files: &HashMap<String, Vec<u8>>) -> Result<AixmDataset, ThrustError> {
        parse_aixm_dataset(&EurocontrolAixmBytes { files: files.clone() })
    }
}

#[cfg(test)]
mod zip_tests {
    use super::read_baseline_entries;
    use crate::error::ThrustError;
    use std::io::{Cursor, Write};
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn archive(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in entries {
            writer.start_file(*name, SimpleFileOptions::default()).unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn documents(bytes: &[u8]) -> Result<Vec<String>, ThrustError> {
        let mut out = Vec::new();
        read_baseline_entries(Cursor::new(bytes), &mut |reader| {
            let mut text = String::new();
            reader.read_to_string(&mut text)?;
            out.push(text);
            Ok(())
        })?;
        Ok(out)
    }

    #[test]
    fn reads_only_nonempty_baseline_documents_with_unicode_paths() {
        let bytes = archive(&[
            ("répertoire/AirportHeliport.BASELINE", "<airport/>"),
            ("Route.BASELINE", "<route/>"),
            ("Empty.BASELINE", ""),
            ("readme.txt", "not XML"),
        ]);
        assert_eq!(documents(&bytes).unwrap(), ["<airport/>", "<route/>"]);
    }

    #[test]
    fn reads_baseline_document_with_legacy_cp437_filename() {
        let mut bytes = archive(&[("x.BASELINE", "<legacy/>")]);
        // Both ZIP headers contain the filename. CP437 byte 0x82 decodes to é
        // and makes zip 9 return an owned name rather than a borrowed UTF-8 name.
        let positions: Vec<_> = bytes
            .windows(b"x.BASELINE".len())
            .enumerate()
            .filter_map(|(index, name)| (name == b"x.BASELINE").then_some(index))
            .collect();
        assert_eq!(positions.len(), 2);
        for position in positions {
            bytes[position] = 0x82;
        }
        assert_eq!(documents(&bytes).unwrap(), ["<legacy/>"]);
    }

    #[test]
    fn propagates_invalid_archive_errors() {
        assert!(matches!(documents(b"not a zip archive"), Err(ThrustError::ZipError(_))));
    }
}
