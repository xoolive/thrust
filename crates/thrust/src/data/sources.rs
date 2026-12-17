//! AIRAC data from several providers, read for the date of a flight.
//!
//! [`AiracSources`] knows where the data of each provider is: a folder of
//! EUROCONTROL AIXM folders (`AIRAC_2611`, `AIRAC_2612`…), a folder of
//! archives of the AIP data set of China (`CN_AIP-DS_*.zip`). For a date,
//! it selects the cycle of each provider ([`eurocontrol_cycle`],
//! [`eaipchina_archive`]), reads it on first use (a cycle is read once, and
//! only when asked for), and merges the providers into one
//! [`AirwayDatabase`], so that a route crossing them is resolved.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};

use crate::data::airac::{airac_code_from_date, effective_date_from_airac_code};
use crate::data::eaipchina::{ArchiveMetadata, EaipChinaArchives};
use crate::data::eurocontrol::database::AirwayDatabase;
use crate::error::ThrustError;

/// The data selected for a provider and a date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedSource {
    /// `eurocontrol` or `eaipchina`.
    pub family: String,
    /// `eurocontrol_aixm` or `eaipchina_aixm`.
    pub label: String,
    /// The folder or the archive read.
    pub path: PathBuf,
    /// Its AIRAC cycle, when known.
    pub airac: Option<String>,
    /// Whether it is the cycle asked for (or in effect at the date asked
    /// for), or the closest one available.
    pub exact: bool,
}

/// The EUROCONTROL AIXM folder to read: `path` itself (a folder of AIXM zip
/// files), or in a folder of such folders (`AIRAC_2612`), the cycle `airac`,
/// or the one in effect at `when`, or the latest one. A cycle missing is
/// replaced by the closest one (`exact` is then false).
pub fn eurocontrol_cycle(
    path: &Path,
    airac: Option<&str>,
    when: Option<DateTime<Utc>>,
) -> Result<SelectedSource, ThrustError> {
    let selected = |path: PathBuf, airac: Option<String>, exact: bool| SelectedSource {
        family: "eurocontrol".to_string(),
        label: "eurocontrol_aixm".to_string(),
        path,
        airac,
        exact,
    };
    let cycle_of = |path: &Path| {
        let name = path.file_name()?.to_str()?;
        let cycle = name.strip_prefix("AIRAC_")?;
        (cycle.len() == 4 && cycle.chars().all(|c| c.is_ascii_digit())).then(|| cycle.to_string())
    };
    if path.join("AirportHeliport.BASELINE.zip").exists() {
        return Ok(selected(path.to_path_buf(), cycle_of(path), true));
    }
    let mut cycles: Vec<(String, PathBuf)> = std::fs::read_dir(path)?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .filter_map(|p| cycle_of(&p).map(|cycle| (cycle, p)))
        .collect();
    if cycles.is_empty() {
        // not a folder of cycles: let the reader say what is wrong
        return Ok(selected(path.to_path_buf(), cycle_of(path), true));
    }
    cycles.sort(); // YYCC
    let wanted = airac
        .map(str::to_string)
        .or_else(|| when.map(|t| airac_code_from_date(t.date_naive())));
    let Some(wanted) = wanted else {
        let (cycle, path) = cycles.pop().expect("not empty");
        return Ok(selected(path, Some(cycle), true));
    };
    if let Some((cycle, path)) = cycles.iter().find(|(c, _)| *c == wanted) {
        return Ok(selected(path.clone(), Some(cycle.clone()), true));
    }
    let target = effective_date_from_airac_code(&wanted)?;
    let (cycle, path) = cycles
        .into_iter()
        .min_by_key(|(cycle, _)| {
            effective_date_from_airac_code(cycle)
                .map(|date| (date - target).num_days().abs())
                .unwrap_or(i64::MAX)
        })
        .expect("not empty");
    Ok(selected(path, Some(cycle), false))
}

/// The archive of the AIP data set of China to read: `path` itself, or in a
/// folder of archives, the one in effect at `when` (or the latest one).
/// Before them all, the earliest one (`exact` is then false).
pub fn eaipchina_archive(path: &Path, when: Option<DateTime<Utc>>) -> Result<SelectedSource, ThrustError> {
    let selected = |path: PathBuf, airac: Option<String>, exact: bool| SelectedSource {
        family: "eaipchina".to_string(),
        label: "eaipchina_aixm".to_string(),
        path,
        airac,
        exact,
    };
    if path.is_file() {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let airac = ArchiveMetadata::from_file_name(name).airac;
        return Ok(selected(path.to_path_buf(), airac, true));
    }
    let archives = EaipChinaArchives::open(path)?.list();
    let (first, last) = match (archives.first(), archives.last()) {
        (Some(first), Some(last)) => (first, last),
        _ => {
            return Err(ThrustError::FileNotFound(format!(
                "no AIP data set of China in {}",
                path.display()
            )))
        }
    };
    let Some(when) = when else {
        return Ok(selected(last.1.clone(), last.0.airac.clone(), true));
    };
    match archives
        .iter()
        .rfind(|(metadata, _)| metadata.effective.is_some_and(|t| t <= when))
    {
        Some((metadata, path)) => Ok(selected(path.clone(), metadata.airac.clone(), true)),
        None => Ok(selected(first.1.clone(), first.0.airac.clone(), false)),
    }
}

/// Where the AIRAC data of each provider is, and the data read so far.
#[derive(Debug, Default)]
pub struct AiracSources {
    eurocontrol: Option<PathBuf>,
    eaipchina: Option<PathBuf>,
    /// The data sets read, by path.
    read: Mutex<HashMap<PathBuf, Arc<AirwayDatabase>>>,
    /// The merged databases, by the paths of their data sets.
    merged: Mutex<HashMap<Vec<PathBuf>, Arc<AirwayDatabase>>>,
}

impl AiracSources {
    pub fn new() -> Self {
        Self::default()
    }

    /// EUROCONTROL AIXM data: a folder of AIXM zip files, or a folder of
    /// such folders (`AIRAC_2612`), one per cycle.
    pub fn set_eurocontrol(&mut self, path: impl Into<PathBuf>) {
        self.eurocontrol = Some(path.into());
        self.clear();
    }

    /// The AIP data set of China: an archive, or a folder of archives.
    pub fn set_eaipchina(&mut self, path: impl Into<PathBuf>) {
        self.eaipchina = Some(path.into());
        self.clear();
    }

    fn clear(&mut self) {
        self.read.lock().expect("lock").clear();
        self.merged.lock().expect("lock").clear();
    }

    /// The data of each provider for a date (or the latest data).
    pub fn select(&self, when: Option<DateTime<Utc>>) -> Result<Vec<SelectedSource>, ThrustError> {
        let mut selected = Vec::new();
        if let Some(path) = &self.eurocontrol {
            selected.push(eurocontrol_cycle(path, None, when)?);
        }
        if let Some(path) = &self.eaipchina {
            selected.push(eaipchina_archive(path, when)?);
        }
        Ok(selected)
    }

    /// The merged database of the providers for a date (or the latest
    /// data): each data set is read on first use, then kept.
    pub fn database(&self, when: Option<DateTime<Utc>>) -> Result<Arc<AirwayDatabase>, ThrustError> {
        let paths: Vec<PathBuf> = self.select(when)?.into_iter().map(|s| s.path).collect();
        if paths.is_empty() {
            return Err(ThrustError::InvalidData("no AIRAC data configured".to_string()));
        }
        if let Some(database) = self.merged.lock().expect("lock").get(&paths) {
            return Ok(database.clone());
        }
        let mut sets = Vec::new();
        for path in &paths {
            let cached = self.read.lock().expect("lock").get(path).cloned();
            let database = match cached {
                Some(database) => database,
                None => {
                    let database = Arc::new(AirwayDatabase::new(path)?);
                    self.read.lock().expect("lock").insert(path.clone(), database.clone());
                    database
                }
            };
            sets.push(database);
        }
        let mut sets = sets.into_iter();
        let first = sets.next().expect("not empty");
        let database = match sets.len() {
            0 => first,
            _ => {
                let mut merged = (*first).clone();
                for other in sets {
                    merged.merge((*other).clone());
                }
                Arc::new(merged)
            }
        };
        self.merged.lock().expect("lock").insert(paths, database.clone());
        Ok(database)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("thrust-sources-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn eurocontrol_cycles_by_date() {
        let dir = temp("eurocontrol");
        for cycle in ["2508", "2606", "2612"] {
            let folder = dir.join(format!("AIRAC_{cycle}"));
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("AirportHeliport.BASELINE.zip"), b"").unwrap();
        }
        let at = |y, m, d| Some(Utc.with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap());
        let cycle = |when| eurocontrol_cycle(&dir, None, when).unwrap();

        assert_eq!(cycle(None).airac.as_deref(), Some("2612"));
        // in effect: 2612 from 26 November 2026
        let exact = cycle(at(2026, 12, 1));
        assert_eq!((exact.airac.as_deref(), exact.exact), (Some("2612"), true));
        // 2507 is missing: 2508 is the closest
        let closest = cycle(at(2025, 7, 26));
        assert_eq!((closest.airac.as_deref(), closest.exact), (Some("2508"), false));
        assert_eq!(closest.path, dir.join("AIRAC_2508"));
        // a cycle folder itself
        let single = eurocontrol_cycle(&dir.join("AIRAC_2606"), None, None).unwrap();
        assert_eq!(single.airac.as_deref(), Some("2606"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn eaipchina_archives_by_date() {
        let dir = temp("eaipchina");
        for name in [
            "CN_AIP-DS_EFF202610281600_AIRAC2611_V0.zip",
            "CN_AIP-DS_EFF202611251600_AIRAC2612_V0.zip",
        ] {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        let at = |y, m, d| Some(Utc.with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap());
        let archive = |when| eaipchina_archive(&dir, when).unwrap();

        assert_eq!(archive(None).airac.as_deref(), Some("2612"));
        assert_eq!(archive(at(2026, 11, 1)).airac.as_deref(), Some("2611"));
        let before = archive(at(2025, 7, 26));
        assert_eq!((before.airac.as_deref(), before.exact), (Some("2611"), false));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
