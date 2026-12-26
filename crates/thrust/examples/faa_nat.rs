//! The current North Atlantic tracks of the FAA, their named points placed
//! with a NASR subscription file if given.
//!
//! cargo run --example faa_nat --features net -- [28DaySubscription_Effective_YYYY-MM-DD.zip]

use std::collections::HashMap;
use std::env;

use thrust::data::faa::nasr::parse_field15_data_from_nasr_zip;
use thrust::data::oceanic::{fetch_faa_nat, resolve_points};

fn main() {
    let args: Vec<String> = env::args().collect();
    let nasr_zip = args.get(1).map(|s| s.as_str());

    match fetch_faa_nat() {
        Ok(mut tracks) => {
            if let Some(nasr_zip) = nasr_zip {
                match parse_field15_data_from_nasr_zip(nasr_zip) {
                    Ok(data) => {
                        let mut positions: HashMap<String, Vec<(f64, f64)>> = HashMap::new();
                        for point in &data.points {
                            let ident = point.identifier.split(':').next().unwrap_or("").to_uppercase();
                            positions
                                .entry(ident)
                                .or_default()
                                .push((point.latitude, point.longitude));
                        }
                        let unresolved =
                            resolve_points(&mut tracks, |name| positions.get(name).cloned().unwrap_or_default());
                        println!("NAT named points left without coordinates: {unresolved}");
                    }
                    Err(e) => eprintln!("Could not load NASR points for resolution: {e}"),
                }
            }

            println!("FAA NAT tracks: {}", tracks.len());
            for track in &tracks {
                let route = track
                    .points
                    .iter()
                    .map(|p| match (p.latitude, p.longitude) {
                        (Some(lat), Some(lon)) => format!("{}({lat:.2},{lon:.2})", p.name),
                        _ => p.name.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                println!(
                    "  - {} dir={:?} route={} east={:?} west={:?}",
                    track.ident, track.direction, route, track.east_levels, track.west_levels,
                );
            }
        }
        Err(e) => eprintln!("Error fetching/parsing FAA NAT tracks: {e}"),
    }
}
