//! Summary of AIXM data: a directory of EUROCONTROL zip files, an archive of
//! the AIP data set of China, or a directory of such archives.
//!
//! cargo run --example aixm_summary -- ~/Downloads/CN_AIP-DS_EFF202611251600_AIRAC2612_V0.zip

use std::{env, path::Path};

use thrust::data::core::aixm51::{airspace::parse_airspaces, dataset::parse_aixm_dataset, open};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(path) = env::args().nth(1) else {
        eprintln!("Usage: aixm_summary <directory or archive>");
        std::process::exit(1);
    };
    let source = open(Path::new(&path), None)?;
    let dataset = parse_aixm_dataset(source.as_ref())?;
    println!("airports: {}", dataset.airports.len());
    println!("points (navaids and designated points): {}", dataset.navaids.len());
    println!("airways (connected parts): {}", dataset.airways.len());

    let airspaces = parse_airspaces(source.as_ref())?;
    let volumes: Vec<_> = airspaces.values().flat_map(|a| a.volumes.iter()).collect();
    let polygons = volumes.iter().filter(|v| v.polygon.len() >= 3).count();
    println!(
        "airspaces: {}, volumes: {}, with a polygon: {polygons}",
        airspaces.len(),
        volumes.len()
    );
    Ok(())
}
