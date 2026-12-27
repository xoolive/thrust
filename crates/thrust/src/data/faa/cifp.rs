//! The Coded Instrument Flight Procedures of the FAA (CIFP): the
//! instrument procedures of the United States in ARINC 424-18, with the
//! points, airports and runways they refer to, free, one file per AIRAC
//! cycle: <https://www.faa.gov/air_traffic/flight_info/aeronav/digital_products/cifp/>.
//!
//! The archive `CIFP_YYMMDD.zip` (named after its effective date:
//! `CIFP_261126.zip`) holds the data, `FAACIFP18` (lines of 132
//! characters, read by [`crate::data::core::arinc424`]), and the readme of
//! the cycle. The cycle is given by the first header record (`HDR01…2612`).
//!
//! The SIDs and STARs are made into [`ProcedureRecord`]s with their legs
//! placed on the points of the same file (see
//! [`crate::data::core::arinc424::procedure_records`]); the approaches are
//! read, not made into records. The archives are read as they are
//! downloaded: one of them, the file `FAACIFP18` itself, or a folder of
//! archives ([`CifpFiles`]).

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use chrono::{DateTime, NaiveDate, Utc};
use zip::read::ZipArchive;

use crate::data::airac::{day_start, effective_date_from_airac_code, select, Selected};
use crate::data::core::arinc424::{self, Arinc424Data, PointIndex};
use crate::data::navaid::NavpointRecord;
use crate::data::procedures::ProcedureRecord;
use crate::data::records::{AirportRecord, Records};
use crate::error::ThrustError;

/// The label of the records built from the CIFP.
pub const LABEL: &str = "faa_cifp";

/// The name of the file of the data, in the archive.
pub const DATA_FILE: &str = "FAACIFP18";

/// The effective date in the name of an archive (`CIFP_261126.zip`:
/// 2026-11-26), if any.
pub fn cifp_effective_date(file_name: &str) -> Option<NaiveDate> {
    let lower = file_name.to_lowercase();
    let date = lower.strip_prefix("cifp_")?.strip_suffix(".zip")?;
    if date.len() != 6 {
        return None;
    }
    NaiveDate::parse_from_str(&format!("20{date}"), "%Y%m%d").ok()
}

/// Where the FAA publishes the archives of the CIFP.
#[cfg(all(not(target_arch = "wasm32"), feature = "net"))]
const CIFP_BASE_URL: &str = "https://aeronav.faa.gov/Upload_313-d/cifp";

/// The name of the archive of the CIFP of a cycle starting at a date
/// (2026-11-26: `CIFP_261126.zip`).
pub fn cifp_file_name(effective: NaiveDate) -> String {
    format!("CIFP_{}.zip", effective.format("%y%m%d"))
}

/// Downloads the archive of the CIFP of an AIRAC cycle into a folder
/// (created if needed), under its official name ([`cifp_file_name`]); a
/// file already there is kept. An error for a cycle not yet published.
/// Requires the feature `net`.
pub fn download_cifp<P: AsRef<Path>>(folder: P, airac_code: &str) -> Result<PathBuf, ThrustError> {
    #[cfg(any(target_arch = "wasm32", not(feature = "net")))]
    {
        let _ = (airac_code, folder);
        Err("CIFP download is disabled; enable feature 'net'".into())
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "net"))]
    {
        let effective = effective_date_from_airac_code(airac_code)?;
        let folder = folder.as_ref();
        std::fs::create_dir_all(folder)?;
        let name = cifp_file_name(effective);
        let output_path = folder.join(&name);
        if output_path.exists() {
            return Ok(output_path);
        }
        let bytes = reqwest::blocking::get(format!("{CIFP_BASE_URL}/{name}"))?
            .error_for_status()?
            .bytes()?;
        // written whole, then renamed: no partial file under the final name
        let partial = output_path.with_extension("zip.part");
        std::fs::write(&partial, &bytes)?;
        std::fs::rename(&partial, &output_path)?;
        Ok(output_path)
    }
}

/// The content of `FAACIFP18` in an archive (at its root or in a folder),
/// its first `limit` bytes only when given.
fn read_zip(path: &Path, limit: Option<u64>) -> Result<String, ThrustError> {
    let file = File::open(path).map_err(|e| ThrustError::FileNotFound(format!("{}: {e}", path.display())))?;
    let mut archive = ZipArchive::new(BufReader::new(file))?;
    let mut index = None;
    for i in 0..archive.len() {
        let name = archive.by_index(i)?.name()?.to_string();
        if name.rsplit('/').next() == Some(DATA_FILE) {
            index = Some(i);
            break;
        }
    }
    let index = index.ok_or_else(|| ThrustError::InvalidData(format!("no {DATA_FILE} in {}", path.display())))?;
    let entry = archive.by_index(index)?;
    let mut bytes = Vec::new();
    match limit {
        Some(limit) => entry.take(limit).read_to_end(&mut bytes)?,
        None => BufReader::new(entry).read_to_end(&mut bytes)?,
    };
    Ok(text_of(bytes))
}

/// The text of bytes, without a copy when they are valid UTF-8.
fn text_of(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// The content of a file: an archive, or `FAACIFP18` itself (its first
/// `limit` bytes only when given).
fn read_path(path: &Path, limit: Option<u64>) -> Result<String, ThrustError> {
    let is_zip = path
        .extension()
        .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("zip"));
    if is_zip {
        return read_zip(path, limit);
    }
    let file = File::open(path).map_err(|e| ThrustError::FileNotFound(format!("{}: {e}", path.display())))?;
    let mut bytes = Vec::new();
    match limit {
        Some(limit) => file.take(limit).read_to_end(&mut bytes)?,
        None => BufReader::new(file).read_to_end(&mut bytes)?,
    };
    Ok(text_of(bytes))
}

/// The effective date of a file: in its name (`CIFP_261126.zip`), else the
/// start of the cycle of its header.
pub fn effective_date(path: &Path) -> Option<NaiveDate> {
    let name = path.file_name()?.to_string_lossy().to_string();
    cifp_effective_date(&name).or_else(|| {
        let header = read_path(path, Some(1024)).ok()?;
        effective_date_from_airac_code(&arinc424::header_cycle(&header)?).ok()
    })
}

/// The data of a cycle of the CIFP.
#[derive(Debug, Clone, Default)]
pub struct Cifp {
    /// The AIRAC cycle of the header (`2612`)
    pub airac: Option<String>,
    pub data: Arinc424Data,
}

impl Cifp {
    /// The data of the content of `FAACIFP18`.
    pub fn from_text(text: &str) -> Self {
        Cifp {
            airac: arinc424::header_cycle(text),
            data: Arinc424Data::from_records(arinc424::parse_records(text)),
        }
    }

    /// The data of a file: an archive (`CIFP_261126.zip`) or `FAACIFP18`.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, ThrustError> {
        Ok(Self::from_text(&read_path(path.as_ref(), None)?))
    }

    /// The SIDs, STARs and approaches, their legs placed on the points of
    /// the file.
    pub fn procedures(&self) -> Vec<ProcedureRecord> {
        let index = PointIndex::new(&self.data);
        let runways = self.data.runways_by_airport();
        arinc424::procedure_records(
            &self.data.legs,
            &|airport| runways.get(airport).cloned().unwrap_or_default(),
            &|fix, airport| index.locate(fix, airport),
            LABEL,
        )
    }

    /// The navaids and waypoints (the terminal ones included), once each
    /// (code, kind and position).
    pub fn navpoints(&self) -> Vec<NavpointRecord> {
        let mut seen = std::collections::HashSet::new();
        self.data
            .points
            .iter()
            .filter(|p| {
                seen.insert((
                    p.ident.clone(),
                    p.is_navaid(),
                    (p.latitude * 1e5).round() as i64,
                    (p.longitude * 1e5).round() as i64,
                ))
            })
            .map(|p| p.record(LABEL))
            .collect()
    }

    /// The airports: their ICAO code (or the FAA identifier of an airport
    /// without ICAO code, `57C`), the FAA identifier as IATA code for an
    /// airport with an ICAO code (`LAX` for `KLAX`: the IATA code of most
    /// airports), the ICAO code of their region (`K2`).
    pub fn airports(&self) -> Vec<AirportRecord> {
        self.data
            .airports
            .iter()
            .map(|a| {
                let icao = a.ident.len() == 4 && a.ident.chars().all(|c| c.is_ascii_alphabetic());
                AirportRecord {
                    code: a.ident.clone(),
                    iata: a.iata.clone().filter(|i| icao && i.len() == 3),
                    icao: icao.then(|| a.ident.clone()),
                    name: a.name.clone(),
                    latitude: a.latitude,
                    longitude: a.longitude,
                    region: Some(a.icao_code.clone()).filter(|r| !r.is_empty()),
                    source: LABEL.to_string(),
                    kind: None,
                }
            })
            .collect()
    }

    /// The records of the data: airports, navigation points, procedures.
    pub fn records(&self) -> Records {
        Records {
            airports: self.airports(),
            navaids: self.navpoints(),
            procedures: self.procedures(),
            ..Default::default()
        }
    }
}

impl crate::data::eurocontrol::database::AirwayDatabase {
    /// The database of the CIFP (see [`open`]: an archive, `FAACIFP18`, or
    /// in a folder the archive in effect at `when`): its SIDs and STARs,
    /// with their points and airports, to be merged with other databases
    /// (the NASR for the other points and the airways) to resolve routes in
    /// field 15.
    pub fn from_cifp(path: &Path, when: Option<DateTime<Utc>>) -> Result<Self, ThrustError> {
        use arinc424::Arinc424Record;
        let text = read_path(&select_file(path, when)?.0, None)?;
        // the legs of the SIDs and STARs (the approaches apart), then only
        // the points and airports they refer to (those of the routes are in
        // the NASR): a fraction of the file is kept
        let legs: Vec<Arinc424Record> = arinc424::parse_records(&text)
            .filter(|r| matches!(r, Arinc424Record::Leg(leg) if matches!(leg.subsection, 'D' | 'E')))
            .collect();
        let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
        for record in &legs {
            if let Arinc424Record::Leg(leg) = record {
                used.insert(leg.airport.clone());
                used.extend(leg.fix.iter().chain(&leg.center_fix).map(|f| f.ident.clone()));
            }
        }
        let others = arinc424::parse_records(&text).filter(|r| match r {
            Arinc424Record::Leg(_) => false,
            Arinc424Record::Point(p) => used.contains(&p.ident),
            Arinc424Record::Airport(a) => used.contains(&a.ident),
            Arinc424Record::Runway(r) => used.contains(&r.airport),
        });
        let cifp = Cifp {
            airac: arinc424::header_cycle(&text),
            data: Arinc424Data::from_records(legs.into_iter().chain(others)),
        };
        drop(text);
        let prefix = format!("{LABEL}/{}", cifp.airac.as_deref().unwrap_or(""));
        let records = cifp.records();
        drop(cifp);
        Ok(Self::from_records(records, &prefix))
    }
}

/// The archives of the CIFP in a folder (`CIFP_YYMMDD.zip`, or another
/// archive or file whose header gives the cycle), by effective date.
#[derive(Debug, Clone, Default)]
pub struct CifpFiles {
    files: Vec<(NaiveDate, PathBuf)>,
}

impl CifpFiles {
    pub fn open<P: AsRef<Path>>(folder: P) -> Result<Self, ThrustError> {
        let folder = folder.as_ref();
        let entries =
            std::fs::read_dir(folder).map_err(|e| ThrustError::FileNotFound(format!("{}: {e}", folder.display())))?;
        let mut files: Vec<(NaiveDate, PathBuf)> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .filter(|p| {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_uppercase())
                    .unwrap_or_default();
                name.ends_with(".ZIP") || name.starts_with(DATA_FILE)
            })
            .filter_map(|p| Some((effective_date(&p)?, p)))
            .collect();
        files.sort();
        Ok(CifpFiles { files })
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The files, by effective date.
    pub fn list(&self) -> &[(NaiveDate, PathBuf)] {
        &self.files
    }

    /// The file in effect at a time (the latest one if `None`): see
    /// [`crate::data::airac::select`].
    pub fn select(&self, when: Option<DateTime<Utc>>) -> Option<Selected<'_, (NaiveDate, PathBuf)>> {
        select(&self.files, when, |(date, _)| Some(day_start(*date)))
    }
}

/// The file to read: `path` itself, or in a folder, the one in effect at
/// `when` (the latest one if `None`; before them all, the earliest one,
/// `false`).
pub fn select_file(path: &Path, when: Option<DateTime<Utc>>) -> Result<(PathBuf, bool), ThrustError> {
    if path.is_file() {
        return Ok((path.to_path_buf(), true));
    }
    let files = CifpFiles::open(path)?;
    let selected = files
        .select(when)
        .ok_or_else(|| ThrustError::FileNotFound(format!("no CIFP file in {}", path.display())))?;
    Ok((selected.entry.1.clone(), selected.in_effect))
}

/// The data of a file, or in a folder, of the file in effect at `when`.
pub fn open(path: &Path, when: Option<DateTime<Utc>>) -> Result<Cifp, ThrustError> {
    Cifp::open(select_file(path, when)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        assert_eq!(
            cifp_effective_date("CIFP_261126.zip"),
            NaiveDate::from_ymd_opt(2026, 11, 26)
        );
        assert_eq!(cifp_effective_date("CIFP_2611.zip"), None);
        assert_eq!(cifp_effective_date("other.zip"), None);
    }

    #[test]
    fn folder() {
        let dir = std::env::temp_dir().join(format!("thrust-cifp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["CIFP_261126.zip", "CIFP_261224.zip", "readme.txt"] {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        // a file named after the data: its header
        let header = "HDR01FAACIFP18      001P013203974092701  31-DEC-202612:30:21  U.S.A. DOT FAA\n";
        std::fs::write(dir.join("FAACIFP18"), header).unwrap();
        let files = CifpFiles::open(&dir).unwrap();
        assert_eq!(files.list().len(), 3);
        let at = |d: &str| Some(day_start(NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap()));
        let pick = |when| select_file(&dir, when).unwrap();
        // 2701: from 21 January 2027
        assert_eq!(pick(None).0, dir.join("FAACIFP18"));
        assert_eq!(pick(at("2026-12-01")).0, dir.join("CIFP_261126.zip"));
        assert_eq!(pick(at("2027-01-20")).0, dir.join("CIFP_261224.zip"));
        let before = pick(at("2026-01-01"));
        assert_eq!((before.0, before.1), (dir.join("CIFP_261126.zip"), false));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
