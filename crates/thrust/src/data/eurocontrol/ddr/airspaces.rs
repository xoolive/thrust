use crate::error::ThrustError;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor};
use std::path::{Path, PathBuf};

use super::{file_name_matches, read_first_zip_entry_bytes};

/// A geographic polygon defined by boundary coordinates (longitude, latitude pairs).
///
/// Polygons are used to represent airspace boundaries in EUROCONTROL DDR (Demand Data Repository) data.
/// Coordinates are stored as (longitude, latitude) tuples and define a closed boundary.
///
/// # Fields
/// - `name`: Identifier or name of the polygon (e.g., "UIR_EGTT")
/// - `coordinates`: Ordered sequence of (lon, lat) pairs forming the boundary
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DdrPolygon {
    pub name: String,
    pub coordinates: Vec<(f64, f64)>, // (lon, lat)
}

/// A vertical section of an airspace sector with altitude bounds and boundary geometry.
///
/// Sectors in EUROCONTROL DDR data are divided into layers (vertical slices) to capture
/// altitude-dependent airspace properties. Each layer represents a portion of an ATC sector
/// between two flight levels.
///
/// # Fields
/// - `designator`: Sector identifier (e.g., "UGTW_S01" for UK London South sector 1)
/// - `polygon_name`: Reference to the geographic boundary polygon
/// - `lower`: Lower flight level bound (feet, mean sea level)
/// - `upper`: Upper flight level bound (feet, mean sea level)
/// - `coordinates`: Boundary coordinates (copied from polygon for convenience)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DdrSectorLayer {
    pub designator: String,
    pub polygon_name: String,
    pub lower: f64,
    pub upper: f64,
    pub coordinates: Vec<(f64, f64)>,
}

/// The header of a file of collapsed sectors (`.spc`):
/// `#;AIRSPACE;2;484;20211104;20211201;7524;EAR_P`.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DdrSpcHeader {
    /// The content of the file (`AIRSPACE`)
    pub content: String,
    /// The version of the format (`2`)
    pub version: Option<String>,
    /// The AIRAC cycle, as a serial number of the NM (`484`)
    pub airac: Option<String>,
    /// The first and last days of validity (`20211104`, `20211201`)
    pub begin: Option<String>,
    pub end: Option<String>,
    /// The number of airspaces (`A` lines) in the file
    pub count: Option<usize>,
    /// The environment of the file (`EAR_P`)
    pub environment: Option<String>,
}

/// A component of a collapsed sector (an `S` line): another collapsed
/// sector, or an elementary sector of the `.sls` file.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DdrSpcComponent {
    pub designator: String,
    /// The type of the component (`ES` elementary sector, `AUA`, `CS`, `FIR`…)
    pub sector_type: Option<String>,
}

/// An airspace made of others (an `A` line of a `.spc` file and the `S`
/// lines after it): `A;LFBBRL;BORDEAUX SECTOR RL;CS;10;_`.
///
/// # Fields
/// - `designator`: the designator of the airspace (`LFBBRL`)
/// - `name`: its name (`BORDEAUX SECTOR RL`)
/// - `sector_type`: its type (`CS` collapsed sector, `AUA`, `CRAS`, `AREA`, `NAS`…)
/// - `count`: the number of components declared
/// - `flag`: the last field, as published (`_` read as None, or `T`)
/// - `components`: the components, with their types
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DdrCollapsedSector {
    pub designator: String,
    pub name: Option<String>,
    pub sector_type: Option<String>,
    pub count: Option<usize>,
    pub flag: Option<String>,
    pub components: Vec<DdrSpcComponent>,
}

/// The content of a `.spc` file.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DdrSpc {
    pub header: Option<DdrSpcHeader>,
    pub sectors: Vec<DdrCollapsedSector>,
}

/// A field of a DDR line: None when empty or `_`.
fn field(value: Option<&&str>) -> Option<String> {
    value
        .map(|v| v.trim())
        .filter(|v| !v.is_empty() && *v != "_")
        .map(str::to_string)
}

impl DdrSpc {
    /// Reads a `.spc` file (`A` and `S` lines, after a `#` header).
    pub fn read<R: BufRead>(reader: R) -> Result<DdrSpc, ThrustError> {
        let mut spc = DdrSpc::default();
        for line in reader.lines() {
            let line = line?;
            let line = line.trim_end_matches(['\r', '\n']);
            if line.trim().is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.split(';').collect();
            match parts[0].trim() {
                "#" if spc.header.is_none() => {
                    spc.header = Some(DdrSpcHeader {
                        content: parts.get(1).map(|s| s.trim().to_string()).unwrap_or_default(),
                        version: field(parts.get(2)),
                        airac: field(parts.get(3)),
                        begin: field(parts.get(4)),
                        end: field(parts.get(5)),
                        count: field(parts.get(6)).and_then(|n| n.parse().ok()),
                        environment: field(parts.get(7)),
                    })
                }
                "A" if parts.len() >= 2 => spc.sectors.push(DdrCollapsedSector {
                    designator: parts[1].trim().to_string(),
                    name: field(parts.get(2)),
                    sector_type: field(parts.get(3)),
                    count: field(parts.get(4)).and_then(|n| n.parse().ok()),
                    flag: field(parts.get(5)),
                    components: Vec::new(),
                }),
                "S" if parts.len() >= 2 => {
                    if let Some(current) = spc.sectors.last_mut() {
                        current.components.push(DdrSpcComponent {
                            designator: parts[1].trim().to_string(),
                            sector_type: field(parts.get(2)),
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(spc)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<DdrSpc, ThrustError> {
        Self::read(BufReader::new(Cursor::new(bytes)))
    }

    /// The layers of each collapsed sector: the layers of the elementary
    /// sectors it is made of, through the collapsed sectors it is made of
    /// (`EDYYUTAX` is made of `EDYYBUTA`, made of elementary sectors), with
    /// the collapsed sector they belong to. A collapsed sector without
    /// elementary sector (`AFI`, made of countries) has none.
    pub fn layers<'a>(&'a self, layers: &'a [DdrSectorLayer]) -> Vec<(&'a DdrCollapsedSector, &'a DdrSectorLayer)> {
        let mut elementary: HashMap<&str, Vec<&DdrSectorLayer>> = HashMap::new();
        for layer in layers {
            elementary.entry(layer.designator.as_str()).or_default().push(layer);
        }
        let collapsed: HashMap<&str, &DdrCollapsedSector> =
            self.sectors.iter().map(|s| (s.designator.as_str(), s)).collect();
        let mut out = Vec::new();
        for sector in &self.sectors {
            // depth first, each component once (no endless loop)
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            let mut stack: Vec<&str> = sector.components.iter().rev().map(|c| c.designator.as_str()).collect();
            while let Some(component) = stack.pop() {
                if !seen.insert(component) {
                    continue;
                }
                if let Some(found) = elementary.get(component) {
                    out.extend(found.iter().map(|layer| (sector, *layer)));
                } else if let Some(inner) = collapsed.get(component) {
                    stack.extend(inner.components.iter().rev().map(|c| c.designator.as_str()));
                }
            }
        }
        out
    }
}

pub fn find_file_with_prefix_suffix<P: AsRef<Path>>(dir: P, prefix: &str, suffix: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.starts_with(prefix) && n.ends_with(suffix))
    })
}

pub fn parse_are_file<P: AsRef<Path>>(path: P) -> Result<HashMap<String, DdrPolygon>, ThrustError> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    parse_are_reader(reader)
}

pub fn parse_are_bytes(bytes: &[u8]) -> Result<HashMap<String, DdrPolygon>, ThrustError> {
    parse_are_reader(BufReader::new(Cursor::new(bytes)))
}

fn parse_are_reader<R: BufRead>(reader: R) -> Result<HashMap<String, DdrPolygon>, ThrustError> {
    let mut polygons = HashMap::new();
    let mut expected_points = 0usize;
    let mut current_name = String::new();
    let mut current_coords: Vec<(f64, f64)> = Vec::new();

    for line in reader.lines() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        if expected_points == 0 {
            if !current_name.is_empty() {
                polygons.insert(
                    current_name.clone(),
                    DdrPolygon {
                        name: current_name.clone(),
                        coordinates: current_coords.clone(),
                    },
                );
            }
            current_coords.clear();
            let parts: Vec<&str> = line.split_whitespace().collect();
            if let (Some(n), Some(name)) = (parts.first(), parts.last()) {
                expected_points = n.parse::<usize>().unwrap_or(0);
                current_name = (*name).to_string();
            }
        } else {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 2 {
                let lat = parts[0].parse::<f64>().unwrap_or(0.0) / 60.0;
                let lon = parts[1].parse::<f64>().unwrap_or(0.0) / 60.0;
                current_coords.push((lon, lat));
            }
            expected_points = expected_points.saturating_sub(1);
        }
    }

    if !current_name.is_empty() && !current_coords.is_empty() {
        polygons.insert(
            current_name.clone(),
            DdrPolygon {
                name: current_name,
                coordinates: current_coords,
            },
        );
    }

    Ok(polygons)
}

pub fn parse_sls_file<P: AsRef<Path>>(
    path: P,
    polygons: &HashMap<String, DdrPolygon>,
) -> Result<Vec<DdrSectorLayer>, ThrustError> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    parse_sls_reader(reader, polygons)
}

pub fn parse_sls_bytes(
    bytes: &[u8],
    polygons: &HashMap<String, DdrPolygon>,
) -> Result<Vec<DdrSectorLayer>, ThrustError> {
    parse_sls_reader(BufReader::new(Cursor::new(bytes)), polygons)
}

fn parse_sls_reader<R: BufRead>(
    reader: R,
    polygons: &HashMap<String, DdrPolygon>,
) -> Result<Vec<DdrSectorLayer>, ThrustError> {
    let mut layers = Vec::new();

    for line in reader.lines() {
        let line = line?;
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 5 {
            continue;
        }
        let designator = parts[0].to_string();
        let polygon_name = parts[2].to_string();
        let lower = parts[3].parse::<f64>().unwrap_or(0.0);
        let upper = parts[4].parse::<f64>().unwrap_or(0.0);
        let coordinates = polygons
            .get(&polygon_name)
            .map(|p| p.coordinates.clone())
            .unwrap_or_default();

        layers.push(DdrSectorLayer {
            designator,
            polygon_name,
            lower,
            upper,
            coordinates,
        });
    }
    Ok(layers)
}

fn parse_layers_from_dir<P: AsRef<Path>>(dir: P, prefix: &str) -> Result<Vec<DdrSectorLayer>, ThrustError> {
    let dir = dir.as_ref();
    let are =
        find_file_with_prefix_suffix(dir, prefix, ".are").ok_or_else(|| format!("Unable to find {prefix}*.are"))?;
    let sls =
        find_file_with_prefix_suffix(dir, prefix, ".sls").ok_or_else(|| format!("Unable to find {prefix}*.sls"))?;
    let polygons = parse_are_file(are)?;
    parse_sls_file(sls, &polygons)
}

fn parse_layers_from_zip<P: AsRef<Path>>(zip_path: P, prefix: &str) -> Result<Vec<DdrSectorLayer>, ThrustError> {
    let are_bytes = read_first_zip_entry_bytes(&zip_path, |entry_name| file_name_matches(entry_name, prefix, ".are"))?;
    let sls_bytes = read_first_zip_entry_bytes(&zip_path, |entry_name| file_name_matches(entry_name, prefix, ".sls"))?;
    let polygons = parse_are_bytes(&are_bytes)?;
    parse_sls_bytes(&sls_bytes, &polygons)
}

pub fn parse_sector_layers_path<P: AsRef<Path>>(path: P) -> Result<Vec<DdrSectorLayer>, ThrustError> {
    let path = path.as_ref();
    if path.is_dir() {
        return parse_layers_from_dir(path, "Sectors_");
    }
    if path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return parse_layers_from_zip(path, "Sectors_");
    }
    Err("DDR sector path must be a folder or a zip archive".into())
}

pub fn parse_fra_layers_path<P: AsRef<Path>>(path: P) -> Result<Vec<DdrSectorLayer>, ThrustError> {
    let path = path.as_ref();
    if path.is_dir() {
        return parse_layers_from_dir(path, "Free_Route_");
    }
    if path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return parse_layers_from_zip(path, "Free_Route_");
    }
    Err("DDR FRA path must be a folder or a zip archive".into())
}

/// Reads a `.spc` file of collapsed sectors (see [`DdrSpc`]).
pub fn parse_spc_file<P: AsRef<Path>>(path: P) -> Result<DdrSpc, ThrustError> {
    DdrSpc::read(BufReader::new(File::open(path)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPC: &str = "#;AIRSPACE;2;484;20211104;20211201;3;EAR_P
A;EDYYUTAX;MUAC EXTENDED;CRAS;2;_
S;EDYYBUTA;AUA
S;MISSING;ES
A;EDYYBUTA;BRUSSELS UTA;AUA;2;T
S;EBBUHI;ES
S;EDYYUTAX;CRAS
A;LFBBRL;BORDEAUX SECTOR RL;CS;1;_
S;LFBBR1;ES
";

    fn layer(designator: &str, lower: f64) -> DdrSectorLayer {
        DdrSectorLayer {
            designator: designator.to_string(),
            polygon_name: format!("{designator}P"),
            lower,
            upper: lower + 100.,
            coordinates: vec![(0., 0.), (1., 0.), (1., 1.)],
        }
    }

    #[test]
    fn collapsed_sectors() {
        let spc = DdrSpc::from_bytes(SPC.as_bytes()).unwrap();
        let header = spc.header.clone().unwrap();
        assert_eq!(header.content, "AIRSPACE");
        assert_eq!(header.airac.as_deref(), Some("484"));
        assert_eq!(header.count, Some(3));
        assert_eq!(header.environment.as_deref(), Some("EAR_P"));
        assert_eq!(spc.sectors.len(), 3);
        let utax = &spc.sectors[0];
        assert_eq!(utax.name.as_deref(), Some("MUAC EXTENDED"));
        assert_eq!(utax.sector_type.as_deref(), Some("CRAS"));
        assert_eq!((utax.count, utax.flag.as_deref()), (Some(2), None));
        assert_eq!(utax.components[0].sector_type.as_deref(), Some("AUA"));
        assert_eq!(spc.sectors[1].flag.as_deref(), Some("T"));

        let layers = [layer("EBBUHI", 245.), layer("EBBUHI", 345.), layer("LFBBR1", 195.)];
        let found = spc.layers(&layers);
        let of = |d: &str| {
            found
                .iter()
                .filter(|(s, _)| s.designator == d)
                .map(|(_, l)| l.lower)
                .collect::<Vec<_>>()
        };
        // through EDYYBUTA, and despite the loop back to EDYYUTAX
        assert_eq!(of("EDYYUTAX"), vec![245., 345.]);
        assert_eq!(of("EDYYBUTA"), vec![245., 345.]);
        assert_eq!(of("LFBBRL"), vec![195.]);
    }
}
