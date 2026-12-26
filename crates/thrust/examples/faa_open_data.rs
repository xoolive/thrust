//! The datasets of the FAA ArcGIS Open Data platform: read from a folder,
//! or downloaded into it first (feature `net`) with `--download`.
//!
//! cargo run --example faa_open_data --features net -- <folder> [--download]

use thrust::data::faa::arcgis::{download_faa_arcgis, read_faa_arcgis_folder};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(folder) = args.get(1) else {
        eprintln!("Usage: {} <folder> [--download]", args[0]);
        std::process::exit(1);
    };
    if args.iter().any(|a| a == "--download") {
        if let Err(e) = download_faa_arcgis(folder) {
            eprintln!("Error downloading FAA open datasets: {e}");
            std::process::exit(1);
        }
    }
    match read_faa_arcgis_folder(folder) {
        Ok(data) => {
            println!("FAA open datasets loaded:");
            println!("- ATS routes: {}", data.ats_routes.len());
            println!("- Designated points: {}", data.designated_points.len());
            println!("- Navaid components: {}", data.navaid_components.len());
            println!("- Airspace boundary: {}", data.airspace_boundary.len());
            println!("- Class airspace: {}", data.class_airspace.len());
            println!("- Special use airspace: {}", data.special_use_airspace.len());
            println!("- Route airspace: {}", data.route_airspace.len());
            println!("- Prohibited airspace: {}", data.prohibited_airspace.len());
        }
        Err(e) => eprintln!("Error loading FAA open datasets: {e}"),
    }
}
