//! The AIXM data sets of the countries (`open_aixm`), in the folder
//! `AIRAC_DATA` (from the environment or a `.env` file); skipped without it.

use dotenvy::dotenv;
use std::env;
use std::path::PathBuf;
use thrust::data::sources::{open_aixm_cycles, AiracSources};

fn open_aixm() -> Option<PathBuf> {
    dotenv().ok();
    let root = env::var("AIRAC_DATA").ok().filter(|v| !v.is_empty())?;
    let path = PathBuf::from(root).join("open_aixm");
    path.is_dir().then_some(path)
}

#[test]
fn cycles_by_country() {
    let Some(path) = open_aixm() else { return };
    let selected = open_aixm_cycles(&path, None);
    assert!(selected.len() >= 4, "{selected:?}");
    assert!(selected.iter().all(|s| s.label == "open_aixm" && s.airac.is_some()));
    assert!(selected.iter().any(|s| s.path.starts_with(path.join("uk"))));
}

#[test]
fn navaids_and_airports() {
    let Some(path) = open_aixm() else { return };
    let mut sources = AiracSources::new();
    sources.set_open_aixm(&path);
    let airports = sources.airports(None).unwrap();
    let heathrow = airports
        .iter()
        .find(|a| a.code == "EGLL" || a.icao.as_deref() == Some("EGLL"));
    assert!(heathrow.is_some_and(|a| a.source == "open_aixm"), "{heathrow:?}");
    let navaids = sources.navaids(None).unwrap();
    // Biggin Hill VOR/DME, in the United Kingdom
    let big = navaids
        .iter()
        .find(|n| n.code == "BIG" && (n.latitude - 51.33).abs() < 0.1);
    assert!(big.is_some_and(|n| n.source == "open_aixm"), "{big:?}");
}

#[test]
fn excluded_countries() {
    let Some(path) = open_aixm() else { return };
    let mut sources = AiracSources::new();
    sources.set_open_aixm(&path);
    sources.set_excluded_countries("open_aixm", ["uk".to_string()]);
    let selected = sources.select(None).unwrap();
    assert!(!selected.is_empty());
    assert!(
        !selected.iter().any(|s| s.path.starts_with(path.join("uk"))),
        "{selected:?}"
    );
    // aiploader, next to it: Japan left aside
    let aiploader = path.with_file_name("aiploader");
    if aiploader.is_dir() {
        sources.set_aiploader(&aiploader);
        sources.set_excluded_countries("aiploader", ["japan".to_string()]);
        let selected = sources.select(None).unwrap();
        let editions = selected
            .iter()
            .find(|s| s.label == "aiploader")
            .and_then(|s| s.airac.clone());
        assert!(
            editions
                .as_deref()
                .is_some_and(|e| e.contains("korea") && !e.contains("japan")),
            "{editions:?}"
        );
    }
}
