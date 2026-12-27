//! The merged views of [`AiracSources`] on the real data sets, in the
//! folder `AIRAC_DATA` (from the environment or a `.env` file): the
//! exports of the SIA (`sia_france`), the CIFP and the NASR of the FAA
//! (`faa_cifp`, `faa_nasr`) and X-Plane (`xplane/xplane11_native_1901.zip`);
//! skipped when one of them is missing.

use dotenvy::dotenv;
use std::env;
use std::path::PathBuf;

use thrust::data::airac::day_start;
use thrust::data::navaid::PointType;
use thrust::data::procedures::{resolve_procedures, ProcedureQuery};
use thrust::data::sources::AiracSources;

fn airac_data(source: &str) -> Option<PathBuf> {
    let _ = dotenv();
    let root = env::var("AIRAC_DATA").ok().filter(|v| !v.is_empty())?;
    let root = match root.strip_prefix("~/") {
        Some(rest) => PathBuf::from(env::var("HOME").ok()?).join(rest),
        None => PathBuf::from(root),
    };
    // the AIXM data of France and China, now under `other_aixm`, else
    // under their former names
    let moved = match source {
        "sia_france" => Some("other_aixm/france"),
        "eaipchina" => Some("other_aixm/china"),
        _ => None,
    };
    moved
        .into_iter()
        .chain([source])
        .map(|s| root.join(s))
        .find(|p| p.exists())
}

#[test]
fn merged_views() {
    let (Some(sia), Some(cifp), Some(nasr), Some(xplane)) = (
        airac_data("sia_france"),
        airac_data("faa_cifp"),
        airac_data("faa_nasr"),
        airac_data("xplane/xplane11_native_1901.zip"),
    ) else {
        return;
    };
    let mut sources = AiracSources::new();
    sources.set_sia_france(sia);
    sources.set_cifp(cifp);
    sources.set_nasr(nasr);
    sources.set_xplane(xplane);
    let when = Some(day_start(chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()));
    let selected = sources.select(when).unwrap();
    let labels: Vec<_> = selected.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["sia_france", "faa_nasr", "faa_cifp", "xplane"]);
    let cifp = &selected[2];
    assert_eq!((cifp.airac.as_deref(), cifp.exact), (Some("2612"), true));

    let navaids = sources.navaids(when).unwrap();
    // the DME of the SIA, the frequency of its channel; once
    let cgn: Vec<_> = navaids
        .iter()
        .filter(|p| p.code == "CGN" && p.kind == "navaid" && p.latitude > 40.)
        .collect();
    assert!(cgn.iter().all(|p| p.source == "sia_france"), "{cgn:#?}");
    let dme = cgn.iter().find(|p| p.r#type == Some(PointType::Dme)).unwrap();
    assert_eq!(dme.channel.as_deref(), Some("82Y"));
    // the VORTAC LAX: NASR first, once (not in the CIFP again)
    let lax: Vec<_> = navaids
        .iter()
        .filter(|p| p.code == "LAX" && p.kind == "navaid" && (p.latitude - 33.933).abs() < 0.01)
        .collect();
    assert_eq!(lax.len(), 1, "{lax:#?}");
    assert_eq!((lax[0].source.as_str(), lax[0].frequency), ("faa_nasr", Some(113.6)));

    let airports = sources.airports(when).unwrap();
    let lfbo: Vec<_> = airports.iter().filter(|a| a.code == "LFBO").collect();
    assert_eq!(lfbo.len(), 1);
    assert_eq!(lfbo[0].source, "sia_france");
    let klax: Vec<_> = airports.iter().filter(|a| a.icao.as_deref() == Some("KLAX")).collect();
    assert_eq!(klax.len(), 1, "{klax:#?}");
    assert_eq!(klax[0].iata.as_deref(), Some("LAX"));

    // the procedures of an airport: X-Plane with it
    let procedures = sources.procedures(when, Some("LFBO")).unwrap();
    let query = ProcedureQuery {
        designator: "AFRI5A",
        airport: Some("LFBO"),
        runway: Some("14L"),
        ..Default::default()
    };
    let afric = resolve_procedures(&procedures, &query);
    assert_eq!(afric.len(), 1);
    assert_eq!(afric[0].source, "xplane");
    let procedures = sources.procedures(when, Some("KLAX")).unwrap();
    let sources_of = |name: &str| {
        let mut found: Vec<_> = procedures
            .iter()
            .filter(|p| p.is_named(name))
            .map(|p| p.source.clone())
            .collect();
        found.dedup();
        found
    };
    // the official sources first, X-Plane last
    assert_eq!(sources_of("ANJLL4"), ["faa_nasr", "faa_cifp", "xplane"]);

    // the procedures of X-Plane without airport: from its index
    let query = ProcedureQuery {
        designator: "AFRIC5A",
        runway: Some("14R"),
        ..Default::default()
    };
    let afric = sources.resolve_procedures(when, &query).unwrap();
    assert_eq!(afric.len(), 1);
    assert_eq!(afric[0].source, "xplane");

    // the routes of field 15: the SIDs and STARs of the CIFP; X-Plane
    // asked only for what the others do not have
    use thrust::data::eurocontrol::database::Endpoint;
    use thrust::data::field15::Field15Parser;
    let database = sources.database(when).unwrap();
    let chaty = database.resolve_sid_routes_at("CHATY5", Some("KLAX"));
    assert!(!chaty.is_empty());
    let stats = || sources.database(when).unwrap().fallback().unwrap().stats();
    let klax = Endpoint {
        airport: Some("KLAX"),
        runway: Some("06R"),
    };
    let segments = sources
        .enrich_route(when, Field15Parser::parse("CHATY5 GMN"), klax, Endpoint::default())
        .unwrap();
    assert_eq!(segments.last().unwrap().end.name().as_deref(), Some("GMN"));
    assert_eq!(stats(), (0, false));
    let lfbo = Endpoint {
        airport: Some("LFBO"),
        runway: Some("14R"),
    };
    let segments = sources
        .enrich_route(when, Field15Parser::parse("AFRI5A AFRIC"), lfbo, Endpoint::default())
        .unwrap();
    let names: Vec<_> = segments.iter().filter_map(|s| s.end.name()).collect();
    assert_eq!(names, ["D143H", "D086L", "FINOT", "AFRIC"]);
    assert_eq!(stats(), (1, true));
}
