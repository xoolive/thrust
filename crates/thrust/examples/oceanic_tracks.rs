//! Parse North Atlantic tracks from a file of the FAA NAT feed (nat.json).
//!
//! cargo run --example oceanic_tracks -- nat.json
use thrust::data::oceanic::parse_faa_nat;

fn main() {
    for path in std::env::args().skip(1) {
        let text = std::fs::read_to_string(&path).expect("cannot read file");
        let tracks = parse_faa_nat(&text).expect("cannot parse");
        for t in tracks {
            let points: Vec<_> = t.points.iter().map(|p| p.name.as_str()).collect();
            println!(
                "{} {:>2} {:<4} {:<5} {} → {} {}",
                t.system,
                t.ident,
                t.direction.as_deref().unwrap_or("?"),
                t.source.as_deref().unwrap_or("?"),
                t.valid_from.as_deref().unwrap_or("?"),
                t.valid_to.as_deref().unwrap_or("?"),
                points.join(" ")
            );
        }
    }
}
