//! A summary of a NASR subscription file.
//!
//! cargo run --example faa_nasr -- 28DaySubscription_Effective_YYYY-MM-DD.zip
//!
//! (to download one: `thrust::data::faa::nasr::download_nasr(folder, airac)`,
//! feature `net`)

use std::env;
use thrust::data::faa::nasr::{load_nasr_cycle_summary, parse_field15_data_from_nasr_zip};

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() != 2 {
        eprintln!("Usage: {} <28DaySubscription_Effective_YYYY-MM-DD.zip>", args[0]);
        std::process::exit(1);
    }

    match load_nasr_cycle_summary(&args[1]) {
        Ok(summary) => {
            println!("FAA NASR cycle {}", summary.airac_code);
            println!("- effective date: {}", summary.effective_date);
            println!("- zip path: {}", summary.zip_path);
            println!("- files: {}", summary.files.len());

            for file in summary.files.iter().take(20) {
                println!(
                    "  - {} | size={} | lines={:?} | cols={:?} | delim={:?}",
                    file.name, file.size_bytes, file.line_count, file.header_columns, file.delimiter
                );
            }
            if summary.files.len() > 20 {
                println!("  ... ({} more files)", summary.files.len() - 20);
            }

            if let Ok(field15_data) = parse_field15_data_from_nasr_zip(&summary.zip_path) {
                println!("NASR Field15-oriented entities:");
                println!("- points: {}", field15_data.points.len());
                println!("- airway segments: {}", field15_data.airways.len());
                println!("- SID designators: {}", field15_data.sid_designators.len());
                println!("- STAR designators: {}", field15_data.star_designators.len());
                println!("- SID legs: {}", field15_data.sid_legs.len());
                println!("- STAR legs: {}", field15_data.star_legs.len());
            }
        }
        Err(e) => eprintln!("Error loading FAA NASR cycle: {e}"),
    }
}
