pub mod airports;
pub mod airspaces;
pub mod freeroute;
pub mod navpoints;
pub mod procedures;
pub mod records;
pub mod routes;

use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::read::ZipArchive;

use crate::error::ThrustError;

pub(crate) fn file_name_matches(entry_name: &str, prefix: &str, suffix: &str) -> bool {
    Path::new(entry_name)
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|name| name.starts_with(prefix) && name.ends_with(suffix))
}

pub(crate) fn read_first_zip_entry_bytes<P: AsRef<Path>>(
    zip_path: P,
    predicate: impl Fn(&str) -> bool,
) -> Result<Vec<u8>, ThrustError> {
    let file = File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)?;
    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name()?.into_owned();
        if predicate(&name) {
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes)?;
            return Ok(bytes);
        }
    }
    Err(ThrustError::ParseError(
        "matching file not found in zip archive".to_string(),
    ))
}
