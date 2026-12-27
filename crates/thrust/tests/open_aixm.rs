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

/// The DDR data sets of EUROCONTROL (`eurocontrol_ddr`, next to
/// `open_aixm`): the cycle of the date, before the AIXM data then.
#[test]
fn ddr_data_sets() {
    use chrono::TimeZone;
    use thrust::data::sources::ddr_data_set;
    let Some(path) = open_aixm()
        .map(|p| p.with_file_name("eurocontrol_ddr"))
        .filter(|p| p.is_dir())
    else {
        return;
    };
    let march = chrono::Utc.with_ymd_and_hms(2019, 3, 10, 12, 0, 0).unwrap();
    let selected = ddr_data_set(&path, Some(march)).expect("a DDR data set");
    assert_eq!(selected.airac.as_deref(), Some("1903"));
    assert!(selected.exact);
    // 1905: itself, or 1904 (not exact) while an archive of archives
    // (`….7z.zip`), left aside
    let may = chrono::Utc.with_ymd_and_hms(2019, 5, 10, 12, 0, 0).unwrap();
    let selected = ddr_data_set(&path, Some(may)).expect("a DDR data set");
    match selected.airac.as_deref() {
        Some("1905") => assert!(selected.exact),
        Some("1904") => assert!(!selected.exact),
        other => panic!("{other:?}"),
    }

    let mut sources = AiracSources::new();
    sources.set_eurocontrol(path.with_file_name("eurocontrol_aixm"));
    sources.set_eurocontrol_ddr(&path);
    let labels: Vec<String> = sources
        .select(Some(march))
        .unwrap()
        .into_iter()
        .map(|s| s.label)
        .collect();
    assert_eq!(labels, ["eurocontrol_ddr", "eurocontrol_aixm"]);
    // today: the AIXM data only, not the DDR data of 2021
    let labels: Vec<String> = sources.select(None).unwrap().into_iter().map(|s| s.label).collect();
    assert_eq!(labels, ["eurocontrol_aixm"]);
    let airports = sources.airports(Some(march)).unwrap();
    assert!(airports.iter().any(|a| a.code == "LFBO"), "{} airports", airports.len());
    let navaids = sources.navaids(Some(march)).unwrap();
    assert!(navaids.iter().any(|n| n.code == "TOU" && n.source == "eurocontrol_ddr"));
}

/// The kind of the airports of AIXM: Lausanne CHUV (LSHV) is a heliport.
#[test]
fn heliports() {
    let Some(path) = open_aixm()
        .map(|p| p.with_file_name("eurocontrol_aixm"))
        .filter(|p| p.is_dir())
    else {
        return;
    };
    let mut sources = AiracSources::new();
    sources.set_eurocontrol(&path);
    let airports = sources.airports(None).unwrap();
    let kind = |code: &str| airports.iter().find(|a| a.code == code).and_then(|a| a.kind.clone());
    assert_eq!(kind("LSHV").as_deref(), Some("heliport"));
    assert_eq!(kind("LFBO").as_deref(), Some("airport"));
}

/// The points of a code's first letters: NARAK, a fix of EUROCONTROL.
#[test]
fn points_by_prefix() {
    let Some(path) = open_aixm()
        .map(|p| p.with_file_name("eurocontrol_aixm"))
        .filter(|p| p.is_dir())
    else {
        return;
    };
    let mut sources = AiracSources::new();
    sources.set_eurocontrol(&path);
    let points = sources.navpoints_starting("nara", None).unwrap();
    assert!(
        points.iter().any(|p| p.code == "NARAK" && p.kind == "fix"),
        "{points:?}"
    );
    assert!(points.iter().all(|p| p.code.starts_with("NARA")));
}

/// The flight information regions of EUROCONTROL, worldwide: HOIST, at sea
/// off Labrador, in Gander.
#[test]
fn firs_at_sea() {
    let _ = dotenv();
    let Some(root) = env::var("AIRAC_DATA").ok().filter(|v| !v.is_empty()) else {
        return;
    };
    let mut sources = AiracSources::new();
    sources.set_eurocontrol(PathBuf::from(root).join("eurocontrol_aixm"));
    let firs = sources.firs(None).unwrap();
    let inside = |(lon, lat): (f64, f64), poly: &[(f64, f64)]| {
        let mut c = false;
        let mut j = poly.len() - 1;
        for i in 0..poly.len() {
            let ((xi, yi), (xj, yj)) = (poly[i], poly[j]);
            if (yi > lat) != (yj > lat) && lon < (xj - xi) * (lat - yi) / (yj - yi) + xi {
                c = !c;
            }
            j = i;
        }
        c
    };
    let hoist: Vec<&str> = firs
        .iter()
        .filter(|f| inside((-57.0, 55.0333), &f.coordinates))
        .map(|f| f.designator.as_str())
        .collect();
    assert_eq!(hoist, ["CZQX"]);
}
