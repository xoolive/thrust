//! The procedures of the real data sets in ARINC 424, in the folder
//! `AIRAC_DATA` (from the environment or a `.env` file); a test is skipped
//! when its data is missing:
//!
//! - `faa_cifp/CIFP_*.zip` (the CIFP of the FAA): the SIDs and STARs of
//!   KLAX, a STAR with transitions, an RF leg, constraints;
//! - `xplane/xplane11_native_1901.zip` (X-Plane 11, AIRAC 1901): the SID
//!   AFRIC5A of LFBO.

use dotenvy::dotenv;
use std::env;
use std::path::PathBuf;

use thrust::data::airac::day_start;
use thrust::data::procedures::{resolve_procedures, ProcedureQuery, ProcedureRecord};

fn airac_data(source: &str) -> Option<PathBuf> {
    let _ = dotenv();
    let root = env::var("AIRAC_DATA").ok().filter(|v| !v.is_empty())?;
    let root = match root.strip_prefix("~/") {
        Some(rest) => PathBuf::from(env::var("HOME").ok()?).join(rest),
        None => PathBuf::from(root),
    };
    let path = root.join(source);
    path.exists().then_some(path)
}

fn fixes(record: &ProcedureRecord) -> Vec<&str> {
    record.legs.iter().filter_map(|l| l.fix.as_deref()).collect()
}

#[test]
fn faa_cifp() {
    let Some(folder) = airac_data("faa_cifp") else {
        return;
    };
    let when = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let cifp = thrust::data::faa::cifp::open(&folder, Some(thrust::data::airac::day_start(when)))
        .expect("unable to read the CIFP");
    assert_eq!(cifp.airac.as_deref(), Some("2612"));
    let records = cifp.procedures();
    // every point of every leg placed, but a navaid missing from the file
    // (the NDB CMY of an approach of KDAF in 2612)
    let unplaced: Vec<_> = records
        .iter()
        .flat_map(|r| r.legs.iter().map(move |l| (r, l)))
        .filter(|(_, l)| l.fix.is_some() && l.latitude.is_none())
        .map(|(r, l)| (r.kind.as_str(), l.fix.as_deref().unwrap_or("")))
        .collect();
    assert_eq!(unplaced, [("APPROACH", "CMY")]);

    let klax: Vec<&ProcedureRecord> = records
        .iter()
        .filter(|r| r.airport.as_deref() == Some("KLAX"))
        .collect();
    let mut sids: Vec<&str> = klax
        .iter()
        .filter(|r| r.is_sid())
        .map(|r| r.designator.as_str())
        .collect();
    sids.dedup();
    assert!(sids.contains(&"CHATY5") && sids.contains(&"GARDY4"), "{sids:?}");

    let query = |designator, runway, transition| ProcedureQuery {
        designator,
        kind: None,
        airport: Some("KLAX"),
        runway,
        transition,
    };
    // a STAR with transitions, constraints of altitude and speed
    let star = resolve_procedures(&records, &query("ANJLL4", Some("25L"), Some("CGNEY")));
    assert_eq!(star.len(), 1);
    let star = &star[0];
    assert_eq!(fixes(star)[..2], ["CGNEY", "SLLRS"]);
    let glesn = star.legs.iter().find(|l| l.fix.as_deref() == Some("GLESN")).unwrap();
    assert_eq!(glesn.altitude.as_ref().unwrap().to_string(), "FL240–FL300");
    assert_eq!(glesn.speed.as_ref().unwrap().to_string(), "280 kt");
    // ANJLL once, where the transition meets the common route
    assert_eq!(fixes(star).iter().filter(|f| **f == "ANJLL").count(), 1);

    // a SID for a runway: the runway transition, then the common route
    let sid = resolve_procedures(&records, &query("CHATY5", Some("06R"), None));
    assert_eq!(sid.len(), 1);
    assert_eq!(sid[0].legs[0].path_terminator.as_deref(), Some("VA"));

    // an RF leg, with its centre and radius
    let rf = records
        .iter()
        .flat_map(|r| &r.legs)
        .find(|l| l.path_terminator.as_deref() == Some("RF"))
        .expect("an RF leg");
    assert!(rf.center.is_some() && rf.radius.is_some_and(|r| r > 0.), "{rf:?}");
    assert!(rf.turn.is_some());

    let airports = cifp.airports();
    let lax = airports.iter().find(|a| a.code == "KLAX").unwrap();
    assert_eq!((lax.iata.as_deref(), lax.source.as_str()), (Some("LAX"), "faa_cifp"));
    let points = cifp.navpoints();
    let lax_vor = points.iter().find(|p| p.code == "LAX" && p.kind == "navaid").unwrap();
    assert_eq!(lax_vor.frequency, Some(113.6));
}

#[test]
fn xplane_cifp() {
    let Some(folder) = airac_data("xplane/xplane11_native_1901.zip") else {
        return;
    };
    let data = thrust::data::xplane::XPlaneNavdata::open(&folder).expect("unable to read X-Plane");
    assert!(data.cifp_airports().len() > 10_000);
    let records = data.procedures("LFBO").unwrap();
    let query = |runway| ProcedureQuery {
        designator: "AFRIC5A",
        kind: Some("SID"),
        airport: Some("LFBO"),
        runway,
        transition: None,
    };
    let afric = resolve_procedures(&records, &query(Some("14L")));
    assert_eq!(afric.len(), 1);
    let afric = &afric[0];
    assert_eq!(afric.label(), "AFRIC5A/AFRI5A (SID LFBO RWY 14L/14R)");
    assert_eq!(fixes(afric), ["D143H", "D143H", "D086L", "FINOT", "AFRIC"]);
    assert!(afric.legs.iter().all(|l| l.fix.is_none() || l.latitude.is_some()));
    assert_eq!(afric.legs[0].altitude.as_ref().unwrap().to_string(), "≥ 2500 ft");
    assert_eq!(afric.legs[1].navaid.as_deref(), Some("TOU"));
    // the designator of the navigation databases too
    let query = ProcedureQuery {
        designator: "AFRI5A",
        ..query(Some("14R"))
    };
    assert_eq!(resolve_procedures(&records, &query).len(), 1);
    // without airport: by the designators of all the files
    assert_eq!(data.procedure_airports("AFRIC5A").unwrap(), ["LFBO"]);
    // all the legs placed, those ending at the airport too (the centroid of
    // its runways)
    let klax = data.procedures("KLAX").unwrap();
    assert!(klax
        .iter()
        .flat_map(|p| p.legs.iter())
        .all(|l| l.fix.is_none() || l.latitude.is_some()));
    let approaches = klax.iter().filter(|p| p.kind == "APPROACH").count();
    assert!(approaches > 50, "{approaches}");
}

#[test]
fn cifp_approaches() {
    let Some(folder) = airac_data("faa_cifp") else {
        return;
    };
    let when = Some(day_start(chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()));
    let cifp = thrust::data::faa::cifp::open(&folder, when).unwrap();
    let records = cifp.procedures();
    let query = ProcedureQuery {
        designator: "I25L",
        kind: Some("APPROACH"),
        airport: Some("KLAX"),
        runway: None,
        transition: Some("SEAVU"),
    };
    let found = resolve_procedures(&records, &query);
    assert_eq!(found.len(), 1);
    let approach = &found[0];
    assert_eq!(approach.label(), "I25L (APPROACH KLAX RWY 25L transition SEAVU)");
    assert_eq!(fixes(approach)[0], "SEAVU");
    let missed: Vec<_> = approach
        .legs
        .iter()
        .filter(|l| l.missed)
        .filter_map(|l| l.fix.as_deref())
        .collect();
    assert_eq!(missed, ["CATLY", "CATLY"]);
}

/// A SID first and a STAR last in field 15: the transition from the point
/// after the SID (`GARDY4 LAS`) and before the STAR (`MERIT ROBUC3`).
#[test]
fn faa_cifp_route_transitions() {
    use thrust::data::eurocontrol::database::{AirwayDatabase, Endpoint};
    use thrust::data::field15::Field15Parser;
    let Some(folder) = airac_data("faa_cifp") else {
        return;
    };
    let when = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let database = AirwayDatabase::from_cifp(&folder, Some(day_start(when))).expect("unable to read the CIFP");
    let segments = database.enrich_route_at(
        Field15Parser::parse("GARDY4 LAS DCT MERIT ROBUC3"),
        Endpoint {
            airport: Some("KLAX"),
            runway: Some("07L"),
        },
        Endpoint {
            airport: Some("KBOS"),
            runway: Some("04R"),
        },
    );
    let names: Vec<_> = segments.iter().filter_map(|s| s.end.name()).collect();
    let after = |name: &str| names[names.iter().position(|n| n == name).unwrap() + 1..].to_vec();
    // the transition LAS of GARDY4
    assert_eq!(after("GARDY")[..3], ["NNAVY", "BLAZN", "LAS"]);
    // the transition MERIT of ROBUC3, no gap from MERIT to ROBUC
    assert_eq!(after("MERIT")[..4], ["RUIZE", "AWLIN", "BANKI", "ROBUC"]);
    assert!(segments.windows(2).all(|w| w[0].end == w[1].start));
}
