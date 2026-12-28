//! AIRAC data from several providers, read for the date of a flight.
//!
//! [`AiracSources`] knows where the data of each provider is: a folder of
//! EUROCONTROL AIXM folders (`AIRAC_2611`, `AIRAC_2612`…), a folder of
//! archives of the AIP data set of China (`CN_AIP-DS_*.zip`), the archives
//! of aiploader, the exports of the SIA (France), the NASR subscription
//! files, the CIFP and the open data portal (ArcGIS) of the FAA, the
//! navigation data of X-Plane. For a date, it selects the cycle of each
//! provider ([`eurocontrol_cycle`], [`eaipchina_archive`]…), reads it on
//! first use (a cycle is read once, and only when asked for), and merges
//! the providers:
//!
//! - into one [`AirwayDatabase`] ([`AiracSources::database`]), so that a
//!   route crossing them is resolved (the official sources with routes:
//!   EUROCONTROL, China, aiploader, SIA France, NASR);
//! - into one list of navigation points ([`AiracSources::navaids`]), of
//!   airports ([`AiracSources::airports`]) and of procedures
//!   ([`AiracSources::procedures`]).

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};

use crate::data::airac::{airac_code_from_date, day_start, effective_date_from_airac_code, select};
use crate::data::eaipchina::{ArchiveMetadata, EaipChinaArchives};
use crate::data::eurocontrol::aixm::EurocontrolAixm;
use crate::data::eurocontrol::database::AirwayDatabase;
use crate::data::eurocontrol::ddr::records::DdrFiles;
use crate::data::navaid::{completed, is_official, NavpointRecord};
use crate::data::procedures::ProcedureRecord;
use crate::data::records::{AirportRecord, Records};
use crate::data::xplane::{XPlaneFallback, XPlaneNavdata};
use crate::error::ThrustError;

/// The data selected for a provider and a date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedSource {
    /// `eurocontrol`, `eaipchina`, `aiploader`, `sia_france`, `faa` or
    /// `xplane`.
    pub family: String,
    /// The label of the records: `eurocontrol_aixm`, `eaipchina_aixm`,
    /// `aiploader`, `sia_france`, `faa_nasr`, `faa_cifp`, `faa_arcgis`,
    /// `xplane`.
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
/// replaced by the latest one before it, else the earliest one (`exact` is
/// then false), as [`select`] does.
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
    // the cycle in effect at the start of the cycle wanted (see
    // `airac::select`): the cycle itself, else the latest one before it,
    // else the earliest one
    let target = day_start(effective_date_from_airac_code(&wanted)?);
    let chosen = select(&cycles, Some(target), |(cycle, _)| {
        effective_date_from_airac_code(cycle).ok().map(day_start)
    })
    .expect("not empty")
    .entry
    .clone();
    let exact = chosen.0 == wanted;
    Ok(selected(chosen.1, Some(chosen.0), exact))
}

/// The label of the DDR data sets of EUROCONTROL (see
/// [`AiracSources::set_eurocontrol_ddr`]).
pub const EUROCONTROL_DDR: &str = crate::data::eurocontrol::ddr::records::LABEL;

/// The cycle in the name of a DDR data set (`ENV_PostOPS_AIRAC_2111_….zip`,
/// `ENV PostOPS AIRAC 1903 ….zip`: 2111, 1903).
pub fn ddr_cycle_of(name: &str) -> Option<String> {
    let start = name.find("AIRAC")? + "AIRAC".len();
    let rest = name.get(start..)?;
    let rest = rest.strip_prefix([' ', '_']).unwrap_or(rest);
    let cycle = rest.get(..4)?;
    cycle.chars().all(|c| c.is_ascii_digit()).then(|| cycle.to_string())
}

/// The DDR data set of EUROCONTROL to read: `path` itself (an archive or a
/// folder of DDR files), or in a folder of archives named after their cycle
/// (`ENV_PostOPS_AIRAC_2111_….zip`), the one in effect at `when` (the rule
/// of [`select`]); for a cycle, the post-operations data before the others.
/// The archives of archives (`….7z.zip`) are left aside.
pub fn ddr_data_set(path: &Path, when: Option<DateTime<Utc>>) -> Option<SelectedSource> {
    let selected = |path: PathBuf, airac: Option<String>, exact: bool| SelectedSource {
        family: "eurocontrol".to_string(),
        label: EUROCONTROL_DDR.to_string(),
        path,
        airac,
        exact,
    };
    let name = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    let is_ddr = |p: &Path| {
        let name = name(p);
        p.is_dir() || (name.to_lowercase().ends_with(".zip") && !name.to_lowercase().contains(".7z"))
    };
    if path.is_file() {
        return Some(selected(path.to_path_buf(), ddr_cycle_of(&name(path)), true));
    }
    let mut sets: Vec<(String, bool, PathBuf)> = std::fs::read_dir(path)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| is_ddr(p))
        .filter_map(|p| ddr_cycle_of(&name(&p)).map(|cycle| (cycle, !name(&p).contains("PostOPS"), p)))
        .collect();
    if sets.is_empty() {
        return None;
    }
    sets.sort();
    sets.dedup_by(|a, b| a.0 == b.0); // the first of a cycle: PostOPS
    let chosen = select(&sets, when, |(cycle, _, _)| {
        effective_date_from_airac_code(cycle).ok().map(day_start)
    })?;
    let (cycle, _, path) = chosen.entry.clone();
    // exact: the cycle of the date itself
    let exact = when.is_none_or(|t| airac_code_from_date(t.date_naive()) == cycle);
    Some(selected(path, Some(cycle), exact))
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
    if archives.is_empty() {
        return Err(ThrustError::FileNotFound(format!(
            "no AIP data set of China in {}",
            path.display()
        )));
    }
    let chosen = select(&archives, when, |(metadata, _)| metadata.effective).expect("not empty");
    let (metadata, path) = chosen.entry;
    Ok(selected(path.clone(), metadata.airac.clone(), chosen.in_effect))
}

/// The editions of aiploader in effect at a date (see
/// [`crate::data::aiploader::at`]), listed in `airac` (`japan 2026-11-26,
/// korea 2026-12-10`); none when the folder has no archive.
pub fn aiploader_editions(root: &Path, when: Option<DateTime<Utc>>) -> Option<SelectedSource> {
    aiploader_editions_without(root, when, &BTreeSet::new())
}

/// As [`aiploader_editions`], without the countries named (the names of
/// their folders).
pub fn aiploader_editions_without(
    root: &Path,
    when: Option<DateTime<Utc>>,
    excluded: &BTreeSet<String>,
) -> Option<SelectedSource> {
    let day = when.map(|t| t.format("%Y-%m-%d").to_string());
    let mut available = crate::data::aiploader::editions(root);
    available.retain(|country, _| !excluded.contains(country));
    if available.is_empty() {
        return None;
    }
    let mut chosen = vec![];
    let mut exact = true;
    for (country, editions) in &available {
        let before: Vec<_> = editions
            .iter()
            .filter(|(d, _)| day.as_ref().is_none_or(|day| d <= day))
            .collect();
        exact &= !before.is_empty();
        let latest = before.last().copied().or(editions.first());
        if let Some((date, _)) = latest {
            chosen.push(format!("{country} {date}"));
        }
    }
    Some(SelectedSource {
        family: "aiploader".to_string(),
        label: "aiploader".to_string(),
        path: root.to_path_buf(),
        airac: Some(chosen.join(", ")),
        exact,
    })
}

/// The NASR subscription file in effect at a date: the file itself, or in a
/// folder the one chosen by [`crate::data::faa::nasr::NasrFiles::select`]
/// (`exact` false before them all).
pub fn nasr_file(path: &Path, when: Option<DateTime<Utc>>) -> Option<SelectedSource> {
    use crate::data::faa::nasr::{nasr_effective_date, NasrFiles};
    let source = |file: PathBuf, exact: bool| {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        SelectedSource {
            family: "faa".to_string(),
            label: "faa_nasr".to_string(),
            airac: nasr_effective_date(&name).map(|d| d.to_string()),
            path: file,
            exact,
        }
    };
    if path.is_file() {
        return Some(source(path.to_path_buf(), true));
    }
    let files = NasrFiles::open(path).ok()?;
    let selected = files.select(when)?;
    Some(source(selected.entry.1.clone(), selected.in_effect))
}

/// The label of the AIXM data sets of the countries (see
/// [`AiracSources::set_open_aixm`]).
pub const OPEN_AIXM: &str = "open_aixm";

/// The cycles of the AIXM data sets of the countries in a folder
/// (`<country>/AIRAC_2613`), each the one in effect at `when` (the rule of
/// [`eurocontrol_cycle`]), in the order of the countries' names.
pub fn open_aixm_cycles(root: &Path, when: Option<DateTime<Utc>>) -> Vec<SelectedSource> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut countries: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    countries.sort();
    countries
        .iter()
        .filter_map(|country| eurocontrol_cycle(country, None, when).ok())
        .filter(|s| EurocontrolAixm::is_folder(&s.path))
        .map(|s| SelectedSource {
            family: OPEN_AIXM.to_string(),
            label: OPEN_AIXM.to_string(),
            ..s
        })
        .collect()
}

/// The export of the SIA in effect at a date: the zip file itself, or in a
/// folder of exports the one chosen by
/// [`crate::data::sia_france::SiaFranceExports::select`] (`exact` false
/// before them all).
pub fn sia_france_export(path: &Path, when: Option<DateTime<Utc>>) -> Option<SelectedSource> {
    use crate::data::sia_france::{ExportMetadata, SiaFranceExports};
    let source = |file: PathBuf, airac: Option<String>, exact: bool| SelectedSource {
        family: "sia_france".to_string(),
        label: "sia_france".to_string(),
        path: file,
        airac,
        exact,
    };
    if path.is_file() {
        let name = path.file_name()?.to_string_lossy().to_string();
        return Some(source(
            path.to_path_buf(),
            ExportMetadata::from_file_name(&name).airac,
            true,
        ));
    }
    let exports = SiaFranceExports::open(path).ok()?;
    let selected = exports.select(when)?;
    let (metadata, file) = selected.entry;
    Some(source(file.clone(), metadata.airac.clone(), selected.in_effect))
}

/// The CIFP of the FAA in effect at a date: the file itself, or in a folder
/// the one chosen by [`crate::data::faa::cifp::select_file`].
pub fn cifp_file(path: &Path, when: Option<DateTime<Utc>>) -> Option<SelectedSource> {
    use crate::data::faa::cifp::{effective_date, select_file};
    let (file, exact) = select_file(path, when).ok()?;
    Some(SelectedSource {
        family: "faa".to_string(),
        label: "faa_cifp".to_string(),
        airac: effective_date(&file).map(airac_code_from_date),
        path: file,
        exact,
    })
}

/// The cycle in the name of X-Plane data: `1901`, `xplane11_native_1901.zip`,
/// `xplane12-native-2613-r1.zip` (Navigraph, a revision after the cycle).
fn xplane_cycle(name: &str) -> Option<String> {
    let name = name.to_lowercase();
    let mut stem = name.strip_suffix(".zip").unwrap_or(&name);
    // the revision: `-r1`, `_r2`
    if let Some(i) = stem.rfind(['-', '_']) {
        let revision = &stem[i + 1..];
        if revision.len() > 1 && revision.starts_with('r') && revision[1..].chars().all(|c| c.is_ascii_digit()) {
            stem = &stem[..i];
        }
    }
    let cycle = stem.rsplit(['-', '_']).next()?;
    let valid = cycle.len() == 4 && cycle.chars().all(|c| c.is_ascii_digit());
    valid.then(|| cycle.to_string())
}

/// The navigation data of X-Plane in effect at a date: `path` itself (a
/// folder with `earth_fix.dat`… or a zip archive), or in a folder of them
/// named after their cycle (`xplane11_native_1901.zip`,
/// `xplane12-native-2613-r1.zip`, `1901`), the one in
/// effect at `when` as [`select`] does.
pub fn xplane_data(path: &Path, when: Option<DateTime<Utc>>) -> Option<SelectedSource> {
    let source = |path: PathBuf, airac: Option<String>, exact: bool| SelectedSource {
        family: "xplane".to_string(),
        label: crate::data::xplane::LABEL.to_string(),
        path,
        airac,
        exact,
    };
    let cycle_of = |path: &Path| xplane_cycle(&path.file_name()?.to_string_lossy());
    let is_data = |path: &Path| {
        path.is_file()
            || path.join(crate::data::xplane::FIX_FILE).exists()
            || path.join(crate::data::xplane::NAV_FILE).exists()
    };
    if is_data(path) {
        return Some(source(path.to_path_buf(), cycle_of(path), true));
    }
    let mut cycles: Vec<(String, PathBuf)> = std::fs::read_dir(path)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_data(p))
        .filter_map(|p| Some((cycle_of(&p)?, p)))
        .collect();
    cycles.sort();
    let chosen = select(&cycles, when, |(cycle, _)| {
        effective_date_from_airac_code(cycle).ok().map(day_start)
    })?;
    let (cycle, path) = chosen.entry.clone();
    Some(source(path, Some(cycle), chosen.in_effect))
}

/// Two records of the same airport (or navaid) further than this (km) are
/// not completed with each other ([`AiracSources::airports`]).
pub const AIRPORT_WITHIN_KM: f64 = 10.;

/// Two navigation points of the same code within this distance (km) are
/// the same point ([`AiracSources::navaids`], as `completed()` in traffic).
pub const NAVAID_WITHIN_KM: f64 = 1.;

fn distance_km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (p1, p2) = (a.0.to_radians(), b.0.to_radians());
    let (dp, dl) = (p2 - p1, (b.1 - a.1).to_radians());
    let h = (dp / 2.).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.).sin().powi(2);
    2. * 6371. * h.min(1.).sqrt().asin()
}

/// The navigation points of several sources, the best first (the official
/// sources first, in their order, then the open ones): one record per
/// point, the first record of a code within [`NAVAID_WITHIN_KM`] (of the
/// same kind, a fix or a navaid, and an NDB apart from the other navaids),
/// completed by the others as [`completed`] does (an open source only
/// completes the frequency). The records of a source at the same place with
/// another type (the VOR and the DME of a VOR/DME) are all kept; a point of
/// an open source alone is kept.
pub fn merge_navpoints(points: Vec<NavpointRecord>) -> Vec<NavpointRecord> {
    let mut points = points;
    // stable: the order of the sources kept within each group
    points.sort_by_key(|p| !is_official(&p.source));
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    let mut order: Vec<String> = vec![];
    for (i, point) in points.iter().enumerate() {
        let code = point.code.to_uppercase();
        groups
            .entry(code.clone())
            .or_insert_with(|| {
                order.push(code);
                vec![]
            })
            .push(i);
    }
    let class = |p: &NavpointRecord| {
        let ndb = p.r#type.as_ref().is_some_and(|t| t.is_ndb());
        (p.kind == "fix", ndb)
    };
    let mut out = Vec::with_capacity(points.len());
    for code in order {
        let members: Vec<NavpointRecord> = groups[&code].iter().map(|&i| points[i].clone().normalized()).collect();
        let mut kept: Vec<&NavpointRecord> = vec![];
        for point in &members {
            let here = (point.latitude, point.longitude);
            let known = kept.iter().any(|k| {
                class(k) == class(point)
                    && (k.source != point.source || k.r#type == point.r#type)
                    && distance_km(here, (k.latitude, k.longitude)) <= NAVAID_WITHIN_KM
            });
            if known {
                continue;
            }
            kept.push(point);
            let others: Vec<NavpointRecord> = members.iter().filter(|o| class(o) == class(point)).cloned().collect();
            out.push(completed(point, &others, NAVAID_WITHIN_KM));
        }
    }
    out
}

/// The airports of several sources, the best first (the official sources
/// first, in their order): one record per airport (the same ICAO code, else
/// the same code, within [`AIRPORT_WITHIN_KM`]), the first one, with its
/// position, its missing fields (name, IATA code, region) completed by the
/// others.
/// The point of the fictive aerodromes of the French AIP, "only used for
/// AFS" (LFPJ, LFFF, LFMM…: 44°59'23"N 8°32'23"W, at sea), which aiploader
/// copies without the description that tells them.
pub fn is_fictive_afs(latitude: f64, longitude: f64) -> bool {
    (latitude - 44.98972).abs() < 0.001 && (longitude + 8.53972).abs() < 0.001
}

pub fn merge_airports(airports: Vec<AirportRecord>) -> Vec<AirportRecord> {
    let mut airports = airports;
    airports.retain(|a| !is_fictive_afs(a.latitude, a.longitude));
    airports.sort_by_key(|a| !is_official(&a.source));
    let key = |a: &AirportRecord| a.icao.clone().unwrap_or_else(|| a.code.clone()).trim().to_uppercase();
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    let mut order: Vec<String> = vec![];
    for (i, airport) in airports.iter().enumerate() {
        groups
            .entry(key(airport))
            .or_insert_with(|| {
                order.push(key(airport));
                vec![]
            })
            .push(i);
    }
    let mut out = Vec::with_capacity(airports.len());
    for code in order {
        let members: Vec<&AirportRecord> = groups[&code].iter().map(|&i| &airports[i]).collect();
        let mut merged: Vec<AirportRecord> = vec![];
        for airport in members {
            let here = (airport.latitude, airport.longitude);
            let same = merged
                .iter_mut()
                .find(|m| distance_km(here, (m.latitude, m.longitude)) <= AIRPORT_WITHIN_KM);
            match same {
                Some(m) => {
                    if m.name.is_none() {
                        m.name = airport.name.clone();
                    }
                    if m.iata.is_none() {
                        m.iata = airport.iata.clone();
                    }
                    if m.icao.is_none() {
                        m.icao = airport.icao.clone();
                    }
                    if m.kind.is_none() {
                        m.kind = airport.kind.clone();
                    }
                    if m.region.is_none() {
                        m.region = airport.region.clone();
                    }
                }
                None => merged.push(airport.clone()),
            }
        }
        out.extend(merged);
    }
    out
}

/// Where the AIRAC data of each provider is, and the data read so far.
/// The records of a data set, once read, behind the lock held while it is
/// read.
type RecordsSlot = Arc<Mutex<Option<Arc<Records>>>>;

#[derive(Debug, Default)]
pub struct AiracSources {
    eurocontrol: Option<PathBuf>,
    eaipchina: Option<PathBuf>,
    aiploader: Option<PathBuf>,
    nasr: Option<PathBuf>,
    sia_france: Option<PathBuf>,
    cifp: Option<PathBuf>,
    arcgis: Option<PathBuf>,
    xplane: Option<PathBuf>,
    open_aixm: Option<PathBuf>,
    eurocontrol_ddr: Option<PathBuf>,
    /// The countries left aside, by label (`aiploader`, `open_aixm`): the
    /// names of their folders.
    excluded: HashMap<String, BTreeSet<String>>,
    /// The data sets read, by path (and editions, for aiploader).
    read: Mutex<HashMap<String, Arc<AirwayDatabase>>>,
    /// The merged databases, by the keys of their data sets.
    merged: Mutex<HashMap<Vec<String>, Arc<AirwayDatabase>>>,
    /// The records of the data sets read, by the same keys: a slot each,
    /// held while it is read, so that a data set asked from two threads at
    /// once is read once.
    records: Mutex<HashMap<String, RecordsSlot>>,
    /// The data of X-Plane read, by path (for the procedures, read by
    /// airport).
    xplane_read: Mutex<HashMap<PathBuf, Arc<XPlaneNavdata>>>,
    /// The source of last resort of the routes, by path of X-Plane
    xplane_fallback: Mutex<HashMap<PathBuf, Arc<XPlaneFallback>>>,
}

/// The key of a data set selected (aiploader: the editions selected, in
/// `airac`, are part of it).
fn key(source: &SelectedSource) -> String {
    format!("{}|{}", source.path.display(), source.airac.as_deref().unwrap_or(""))
}

/// The labels of the data sets merged into the routes of
/// [`AiracSources::database`].
const ROUTE_LABELS: [&str; 8] = [
    "eurocontrol_aixm",
    EUROCONTROL_DDR,
    "open_aixm",
    "eaipchina_aixm",
    "aiploader",
    "faa_nasr",
    "sia_france",
    "faa_cifp",
];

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

    /// The DDR data sets of EUROCONTROL (environment files: navigation
    /// points, routes, airports, sectors): an archive, or a folder of
    /// archives named after their cycle (`ENV_PostOPS_AIRAC_2111_….zip`).
    /// Read for their own cycle only, when the AIXM data of EUROCONTROL
    /// lack it, and then before them (or without AIXM data).
    pub fn set_eurocontrol_ddr(&mut self, path: impl Into<PathBuf>) {
        self.eurocontrol_ddr = Some(path.into());
        self.clear();
    }

    /// The AIP data set of China: an archive, or a folder of archives.
    pub fn set_eaipchina(&mut self, path: impl Into<PathBuf>) {
        self.eaipchina = Some(path.into());
        self.clear();
    }

    /// The archives of aiploader (`<root>/<region>/<country>/<date>.tar.zst`: Japan,
    /// Korea, Kazakhstan…): for each country and table, the latest edition in
    /// effect at the date.
    pub fn set_aiploader(&mut self, path: impl Into<PathBuf>) {
        self.aiploader = Some(path.into());
        self.clear();
    }

    /// FAA NASR subscription files: a zip
    /// (`28DaySubscription_Effective_YYYY-MM-DD.zip`), or a folder of them.
    pub fn set_nasr(&mut self, path: impl Into<PathBuf>) {
        self.nasr = Some(path.into());
        self.clear();
    }

    /// The exports of the SIA (France): a zip
    /// (`export_xml_bd_sia_<date>-v<NN>.zip`), or a folder of them.
    pub fn set_sia_france(&mut self, path: impl Into<PathBuf>) {
        self.sia_france = Some(path.into());
        self.clear();
    }

    /// The CIFP of the FAA: an archive (`CIFP_YYMMDD.zip`), `FAACIFP18`, or
    /// a folder of archives.
    pub fn set_cifp(&mut self, path: impl Into<PathBuf>) {
        self.cifp = Some(path.into());
        self.clear();
    }

    /// The layers of the open data portal of the FAA, in a folder (see
    /// [`crate::data::faa::arcgis::download_faa_arcgis`]): not by cycle.
    pub fn set_arcgis(&mut self, path: impl Into<PathBuf>) {
        self.arcgis = Some(path.into());
        self.clear();
    }

    /// The AIXM 5.1 data sets some countries publish, in the layout of
    /// EUROCONTROL (`<root>/<country>/AIRAC_2613/AirportHeliport.BASELINE.zip`):
    /// for each country, the cycle in effect at the date.
    pub fn set_open_aixm(&mut self, path: impl Into<PathBuf>) {
        self.open_aixm = Some(path.into());
        self.clear();
    }

    /// The navigation data of X-Plane: a folder or a zip archive
    /// (`xplane11_native_1901.zip`), or a folder of them named after their
    /// cycle. An open source: its points only complete the frequencies of
    /// the others.
    pub fn set_xplane(&mut self, path: impl Into<PathBuf>) {
        self.xplane = Some(path.into());
        self.clear();
    }

    /// Leaves aside the countries named (the names of their folders:
    /// `japan`, `uk`) of a provider by countries (`aiploader`, `open_aixm`),
    /// in place of those left aside before.
    pub fn set_excluded_countries(&mut self, label: &str, countries: impl IntoIterator<Item = String>) {
        self.excluded.insert(label.to_string(), countries.into_iter().collect());
        self.clear();
    }

    /// The countries left aside of a provider.
    fn excluded(&self, label: &str) -> BTreeSet<String> {
        self.excluded.get(label).cloned().unwrap_or_default()
    }

    fn clear(&mut self) {
        self.read.lock().expect("lock").clear();
        self.merged.lock().expect("lock").clear();
        self.records.lock().expect("lock").clear();
        self.xplane_read.lock().expect("lock").clear();
        self.xplane_fallback.lock().expect("lock").clear();
    }

    /// The data of each provider for a date (or the latest data): the
    /// official sources first, X-Plane last.
    pub fn select(&self, when: Option<DateTime<Utc>>) -> Result<Vec<SelectedSource>, ThrustError> {
        let mut selected = Vec::new();
        let aixm = self
            .eurocontrol
            .as_ref()
            .map(|path| eurocontrol_cycle(path, None, when))
            .transpose()?;
        let ddr = self.eurocontrol_ddr.as_ref().and_then(|path| ddr_data_set(path, when));
        // The DDR data only for their own cycle (2019, before the first AIXM
        // data), then before the AIXM data; or without AIXM data. Not
        // otherwise: those of 2021 would bring today the aerodromes gone
        // since (LILS, without a name).
        let ddr = ddr.filter(|d| aixm.as_ref().is_none_or(|a| d.exact && !a.exact));
        selected.extend(ddr);
        selected.extend(aixm);
        if let Some(path) = &self.eaipchina {
            selected.push(eaipchina_archive(path, when)?);
        }
        if let Some(path) = &self.sia_france {
            selected.extend(sia_france_export(path, when));
        }
        if let Some(path) = &self.open_aixm {
            let excluded = self.excluded(OPEN_AIXM);
            selected.extend(open_aixm_cycles(path, when).into_iter().filter(|s| {
                // the folder of the country, right under the root
                let country = s.path.strip_prefix(path).ok().and_then(|p| p.components().next());
                !country.is_some_and(|c| excluded.contains(&c.as_os_str().to_string_lossy().to_string()))
            }));
        }
        if let Some(path) = &self.aiploader {
            selected.extend(aiploader_editions_without(path, when, &self.excluded("aiploader")));
        }
        if let Some(path) = &self.nasr {
            selected.extend(nasr_file(path, when));
        }
        if let Some(path) = &self.cifp {
            selected.extend(cifp_file(path, when));
        }
        if let Some(path) = self.arcgis.as_ref().filter(|p| p.is_dir()) {
            selected.push(SelectedSource {
                family: "faa".to_string(),
                label: "faa_arcgis".to_string(),
                path: path.clone(),
                airac: None,
                exact: true,
            });
        }
        if let Some(path) = &self.xplane {
            selected.extend(xplane_data(path, when));
        }
        Ok(selected)
    }

    /// The merged database of the providers for a date (or the latest
    /// data), in the order of [`Self::select`]: each data set is read on
    /// first use, then kept. The open data portal of the FAA is not part of
    /// it; X-Plane is its source of last resort (see
    /// [`AirwayDatabase::complete_route`] and [`Self::enrich_route`]): its
    /// data are read only for the features of a route found nowhere else.
    pub fn database(&self, when: Option<DateTime<Utc>>) -> Result<Arc<AirwayDatabase>, ThrustError> {
        Ok(self.database_entry(when)?.1)
    }

    /// The database of a date, and its key in the databases kept.
    fn database_entry(&self, when: Option<DateTime<Utc>>) -> Result<(Vec<String>, Arc<AirwayDatabase>), ThrustError> {
        let all = self.select(when)?;
        let xplane = all
            .iter()
            .find(|s| s.label == crate::data::xplane::LABEL)
            .map(|s| s.path.clone());
        let selected: Vec<SelectedSource> = all
            .into_iter()
            .filter(|s| ROUTE_LABELS.contains(&s.label.as_str()))
            .collect();
        if selected.is_empty() && xplane.is_none() {
            return Err(ThrustError::InvalidData("no AIRAC data configured".to_string()));
        }
        let mut keys: Vec<String> = selected.iter().map(key).collect();
        if let Some(path) = &xplane {
            keys.push(format!("xplane|{}", path.display()));
        }
        if let Some(database) = self.merged.lock().expect("lock").get(&keys) {
            return Ok((keys, database.clone()));
        }
        let mut sets = Vec::new();
        for (source, key) in selected.iter().zip(&keys) {
            let cached = self.read.lock().expect("lock").get(key).cloned();
            let database = match cached {
                Some(database) => database,
                None => {
                    let database = Arc::new(match source.label.as_str() {
                        "aiploader" => {
                            AirwayDatabase::from_aiploader_without(&source.path, when, &self.excluded("aiploader"))?
                        }
                        "faa_nasr" => AirwayDatabase::from_nasr(&source.path)?,
                        "sia_france" => AirwayDatabase::from_sia_france(&source.path, None)?,
                        "faa_cifp" => AirwayDatabase::from_cifp(&source.path, None)?,
                        EUROCONTROL_DDR => AirwayDatabase::from_records(
                            DdrFiles::from_path(&source.path)?.records()?,
                            &format!("{EUROCONTROL_DDR}/{}", source.airac.as_deref().unwrap_or("")),
                        ),
                        OPEN_AIXM => {
                            AirwayDatabase::from_source(&EurocontrolAixm::with_label(&source.path, OPEN_AIXM))?
                        }
                        _ => AirwayDatabase::new(&source.path)?,
                    });
                    self.read.lock().expect("lock").insert(key.clone(), database.clone());
                    database
                }
            };
            sets.push(database);
        }
        let mut sets = sets.into_iter();
        let mut database = match (sets.next(), sets.len()) {
            (None, _) => Arc::new(AirwayDatabase::default()),
            (Some(first), 0) => first,
            (Some(first), _) => {
                let mut merged = (*first).clone();
                for other in sets {
                    merged.merge((*other).clone());
                }
                Arc::new(merged)
            }
        };
        if let Some(path) = xplane {
            let fallback = self
                .xplane_fallback
                .lock()
                .expect("lock")
                .entry(path.clone())
                .or_insert_with(|| Arc::new(XPlaneFallback::new(path)))
                .clone();
            Arc::make_mut(&mut database).set_fallback(fallback);
        }
        self.merged.lock().expect("lock").insert(keys.clone(), database.clone());
        Ok((keys, database))
    }

    /// The segments of a route of field 15 at a date (see
    /// [`AirwayDatabase::enrich_route_at`]), resolved with the database of
    /// the date; the features found nowhere are then looked for in X-Plane
    /// (if given), and only those are added to the database, which keeps
    /// them.
    pub fn enrich_route(
        &self,
        when: Option<DateTime<Utc>>,
        elements: Vec<crate::data::field15::Field15Element>,
        origin: crate::data::eurocontrol::database::Endpoint,
        destination: crate::data::eurocontrol::database::Endpoint,
    ) -> Result<Vec<crate::data::eurocontrol::database::ResolvedRouteSegment>, ThrustError> {
        let (keys, _) = self.database_entry(when)?;
        let mut merged = self.merged.lock().expect("lock");
        let database = merged.get_mut(&keys).expect("kept");
        if database.fallback().is_some() {
            Arc::make_mut(database).complete_route(&elements, &origin, &destination)?;
        }
        Ok(database.enrich_route_at(elements, origin, destination))
    }

    /// The data of X-Plane of a selection, read once.
    fn xplane_navdata(&self, path: &Path) -> Result<Arc<XPlaneNavdata>, ThrustError> {
        if let Some(found) = self.xplane_read.lock().expect("lock").get(path) {
            return Ok(found.clone());
        }
        let data = Arc::new(XPlaneNavdata::open(path)?);
        self.xplane_read
            .lock()
            .expect("lock")
            .insert(path.to_path_buf(), data.clone());
        Ok(data)
    }

    /// The records of a data set selected for a date, read once.
    pub fn records_of(
        &self,
        source: &SelectedSource,
        when: Option<DateTime<Utc>>,
    ) -> Result<Arc<Records>, ThrustError> {
        let key = key(source);
        let slot = self.records.lock().expect("lock").entry(key).or_default().clone();
        let mut slot = slot.lock().expect("lock");
        if let Some(found) = slot.as_ref() {
            return Ok(found.clone());
        }
        let path = source.path.as_path();
        let records = match source.label.as_str() {
            OPEN_AIXM => crate::data::records::aixm_records(&EurocontrolAixm::with_label(path, OPEN_AIXM))?,
            "eurocontrol_aixm" | "eaipchina_aixm" => {
                crate::data::records::aixm_records(crate::data::core::aixm51::open(path, None)?.as_ref())?
            }
            "aiploader" => {
                let editions = crate::data::aiploader::at_without(path, when, &self.excluded("aiploader"))?;
                let editions: Vec<_> = editions.iter().collect();
                crate::data::records::edition_records(&editions, "aiploader")
            }
            "sia_france" => {
                let edition = crate::data::sia_france::SiaFranceExport::open(path)?.edition()?;
                crate::data::records::edition_records(&[&edition], "sia_france")
            }
            "faa_nasr" => {
                let data = crate::data::faa::nasr::parse_resolver_data_from_nasr_bytes(&std::fs::read(path)?)?;
                Records {
                    airports: data.airports,
                    navaids: data.navaids,
                    airways: data.airways,
                    airspaces: data.airspaces.iter().filter_map(|a| a.record()).collect(),
                    procedures: data.procedures,
                }
            }
            "faa_cifp" => crate::data::faa::cifp::Cifp::open(path)?.records(),
            EUROCONTROL_DDR => DdrFiles::from_path(path)?.records()?,
            "faa_arcgis" => {
                use crate::data::faa::arcgis::{
                    features_values, geojson_features, parse_arcgis_features, read_faa_arcgis_file,
                };
                // the layers of points and routes only, not the airspaces
                // (the class airspaces alone: 116 MB compressed)
                let mut features = Vec::new();
                for name in [
                    "faa_airports.json",
                    "faa_ats_routes.json",
                    "faa_designated_points.json",
                    "faa_navaid_components.json",
                ] {
                    if let Some(payload) = read_faa_arcgis_file(path, name)? {
                        features.extend(features_values(&geojson_features(&payload)));
                    }
                }
                let dataset = parse_arcgis_features(&features);
                Records {
                    airports: dataset.airports,
                    navaids: dataset.navaids,
                    airways: dataset.airways,
                    ..Default::default()
                }
            }
            "xplane" => self.xplane_navdata(path)?.records(),
            label => return Err(ThrustError::InvalidData(format!("unknown source {label}"))),
        };
        let records = Arc::new(records);
        *slot = Some(records.clone());
        Ok(records)
    }

    /// The records of every data set selected for a date.
    fn all_records(&self, when: Option<DateTime<Utc>>) -> Result<Vec<Arc<Records>>, ThrustError> {
        let selected = self.select(when)?;
        // each data set on its own thread: they are independent (seconds
        // each for EUROCONTROL, the FAA layers, X-Plane)
        #[cfg(not(target_arch = "wasm32"))]
        {
            std::thread::scope(|scope| {
                let handles: Vec<_> = selected
                    .iter()
                    .map(|source| scope.spawn(move || self.records_of(source, when)))
                    .collect();
                handles.into_iter().map(|h| h.join().expect("records thread")).collect()
            })
        }
        #[cfg(target_arch = "wasm32")]
        selected.iter().map(|source| self.records_of(source, when)).collect()
    }

    /// The navigation points of the providers for a date, merged (see
    /// [`merge_navpoints`]): one record per point, the official sources
    /// first, completed by the others (X-Plane only completes the
    /// frequencies).
    pub fn navaids(&self, when: Option<DateTime<Utc>>) -> Result<Vec<NavpointRecord>, ThrustError> {
        let points = self
            .all_records(when)?
            .iter()
            .flat_map(|r| r.navaids.iter().cloned())
            .collect();
        Ok(merge_navpoints(points))
    }

    /// The flight information regions of the EUROCONTROL AIXM data for a
    /// date (worldwide: Gander, Shanwick, Oakland Oceanic), one record per
    /// volume, to name the place of a point at sea. Reads all the
    /// airspaces of the cycle (seconds): keep the result.
    pub fn firs(&self, when: Option<DateTime<Utc>>) -> Result<Vec<crate::data::records::AirspaceRecord>, ThrustError> {
        let Some(path) = &self.eurocontrol else {
            return Ok(Vec::new());
        };
        let is_fir =
            |a: &crate::data::records::AirspaceRecord| a.type_.as_deref() == Some("FIR") && a.coordinates.len() >= 3;
        // the airspaces of the records when the cycle is among them (read
        // once for the navaids and the airports)
        if let Some(source) = self.select(when)?.into_iter().find(|s| s.label == "eurocontrol_aixm") {
            let records = self.records_of(&source, when)?;
            return Ok(records.airspaces.iter().filter(|a| is_fir(a)).cloned().collect());
        }
        let cycle = eurocontrol_cycle(path, None, when)?;
        let source = crate::data::eurocontrol::aixm::EurocontrolAixm::new(&cycle.path);
        Ok(crate::data::records::aixm_airspaces(&source)?
            .into_iter()
            .filter(is_fir)
            .collect())
    }

    /// The points of the providers for a date whose code starts with
    /// `prefix` (upper case), merged (see [`merge_navpoints`]): fixes and
    /// navaids, to look one up by its first letters.
    pub fn navpoints_starting(
        &self,
        prefix: &str,
        when: Option<DateTime<Utc>>,
    ) -> Result<Vec<NavpointRecord>, ThrustError> {
        let prefix = prefix.trim().to_uppercase();
        if prefix.is_empty() {
            return Ok(Vec::new());
        }
        let points = self
            .all_records(when)?
            .iter()
            .flat_map(|r| r.navaids.iter().filter(|p| p.code.starts_with(&prefix)).cloned())
            .collect();
        Ok(merge_navpoints(points))
    }

    /// The airports of the providers for a date, merged (see
    /// [`merge_airports`]).
    pub fn airports(&self, when: Option<DateTime<Utc>>) -> Result<Vec<AirportRecord>, ThrustError> {
        let airports = self
            .all_records(when)?
            .iter()
            .flat_map(|r| r.airports.iter().cloned())
            .collect();
        Ok(merge_airports(airports))
    }

    /// The SIDs, STARs and approaches of the providers for a date (of an
    /// airport, if given), the official sources first: all of them, each
    /// source with its own records
    /// ([`crate::data::procedures::resolve_procedures`] selects among them).
    /// The procedures of X-Plane are read by airport: only with an airport
    /// (see [`Self::resolve_procedures`] otherwise).
    pub fn procedures(
        &self,
        when: Option<DateTime<Utc>>,
        airport: Option<&str>,
    ) -> Result<Vec<ProcedureRecord>, ThrustError> {
        let of_airport = |p: &ProcedureRecord| {
            airport.is_none_or(|a| p.airport.as_deref().is_some_and(|b| b.eq_ignore_ascii_case(a.trim())))
        };
        let mut out = vec![];
        for source in self.select(when)? {
            if source.label == crate::data::xplane::LABEL {
                if let Some(airport) = airport {
                    let data = self.xplane_navdata(&source.path)?;
                    out.extend(data.procedures(airport)?.iter().cloned());
                }
                continue;
            }
            let records = self.records_of(&source, when)?;
            out.extend(records.procedures.iter().filter(|p| of_airport(p)).cloned());
        }
        Ok(out)
    }

    /// The procedures of a query for a date (see
    /// [`crate::data::procedures::resolve_procedures`]), from all the
    /// providers, the official sources first; those of X-Plane without
    /// airport from the airports having a procedure of the designator (see
    /// [`XPlaneNavdata::procedure_airports`]).
    pub fn resolve_procedures(
        &self,
        when: Option<DateTime<Utc>>,
        query: &crate::data::procedures::ProcedureQuery,
    ) -> Result<Vec<ProcedureRecord>, ThrustError> {
        let mut records = vec![];
        for source in self.select(when)? {
            if source.label == crate::data::xplane::LABEL {
                let data = self.xplane_navdata(&source.path)?;
                match query.airport {
                    Some(airport) => records.extend(data.procedures(airport)?.iter().cloned()),
                    None => records.extend(data.procedures_named(query.designator)?),
                }
                continue;
            }
            records.extend(self.records_of(&source, when)?.procedures.iter().cloned());
        }
        Ok(crate::data::procedures::resolve_procedures(&records, query))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn xplane_cycles_in_names() {
        use super::xplane_cycle;
        assert_eq!(xplane_cycle("xplane11_native_1901.zip").as_deref(), Some("1901"));
        assert_eq!(xplane_cycle("xplane12-native-2613-r1.zip").as_deref(), Some("2613"));
        assert_eq!(xplane_cycle("XPLANE12-NATIVE-2613-R2.ZIP").as_deref(), Some("2613"));
        assert_eq!(xplane_cycle("1901").as_deref(), Some("1901"));
        assert_eq!(xplane_cycle("navdata.zip"), None);
    }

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

    fn point(source: &str, code: &str, type_: &str, latitude: f64, frequency: Option<f64>) -> NavpointRecord {
        NavpointRecord {
            code: code.to_string(),
            identifier: code.to_string(),
            kind: if type_ == "FIX" { "fix" } else { "navaid" }.to_string(),
            latitude,
            longitude: 1.3,
            point_type: Some(type_.to_string()),
            frequency,
            source: source.to_string(),
            ..Default::default()
        }
        .normalized()
    }

    #[test]
    fn merged_navpoints() {
        let points = vec![
            // X-Plane first: the official sources come first anyway
            point("xplane", "TOU", "VOR", 43.6808, Some(117.7)),
            point("xplane", "TOU", "DME", 43.6808, Some(117.7)),
            point("xplane", "XPL", "NDB", 45., Some(400.)),
            point("sia_france", "TOU", "VOR", 43.681, None),
            point("sia_france", "TOU", "DME", 43.681, None),
            point("faa_cifp", "TOU", "VORTAC", 48.3, Some(112.2)),
            point("eurocontrol_aixm", "TOU", "VOR/DME", 43.6809, None),
            // a fix of the same code: apart
            point("eurocontrol_aixm", "TOU", "FIX", 43.6809, None),
        ];
        let merged = merge_navpoints(points);
        let summary: Vec<_> = merged
            .iter()
            .map(|p| {
                (
                    p.code.as_str(),
                    p.source.as_str(),
                    p.r#type.as_ref().map(|t| t.to_string()),
                    p.frequency,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                // the official sources first, in their order: the VOR/DME
                // of EUROCONTROL is the VOR and the DME of the SIA
                ("TOU", "sia_france", Some("VOR".to_string()), Some(117.7)),
                ("TOU", "sia_france", Some("DME".to_string()), Some(117.7)),
                ("TOU", "faa_cifp", Some("VORTAC".to_string()), Some(112.2)),
                ("TOU", "eurocontrol_aixm", Some("FIX".to_string()), None),
                ("XPL", "xplane", Some("NDB".to_string()), Some(400.)),
            ]
        );
        // the frequency from X-Plane, the channel derived from it
        assert_eq!(merged[1].channel.as_deref(), Some("124X"));
    }

    #[test]
    fn merged_airports() {
        let airport = |source: &str, icao: &str, name: Option<&str>, iata: Option<&str>, latitude: f64| AirportRecord {
            code: icao.to_string(),
            icao: Some(icao.to_string()),
            iata: iata.map(String::from),
            name: name.map(String::from),
            latitude,
            longitude: 1.36,
            region: None,
            source: source.to_string(),
            kind: None,
        };
        let merged = merge_airports(vec![
            airport("xplane", "LFBO", Some("Toulouse Blagnac"), Some("TLS"), 43.63),
            airport("eurocontrol_aixm", "LFBO", None, None, 43.6293),
            airport("sia_france", "LFBO", Some("TOULOUSE BLAGNAC"), None, 43.6294),
            // far away: another airport
            airport("faa_cifp", "LFBO", Some("ELSEWHERE"), None, 40.),
        ]);
        assert_eq!(merged.len(), 2);
        let lfbo = &merged[0];
        assert_eq!((lfbo.source.as_str(), lfbo.latitude), ("eurocontrol_aixm", 43.6293));
        assert_eq!(lfbo.name.as_deref(), Some("TOULOUSE BLAGNAC"));
        assert_eq!(lfbo.iata.as_deref(), Some("TLS"));
        assert_eq!(merged[1].name.as_deref(), Some("ELSEWHERE"));
        // the fictive aerodromes of the French AIP, as aiploader has them
        let mut taverny = airport("aiploader", "LFPJ", Some("TAVERNY"), None, 44.9897222);
        taverny.longitude = -8.5397239;
        assert!(merge_airports(vec![taverny]).is_empty());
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
