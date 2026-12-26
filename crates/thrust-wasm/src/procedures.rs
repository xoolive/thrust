//! The SIDs and STARs of a resolver, resolved with the rules of
//! `thrust::data::procedures` (the same as in the Python binding).

use crate::models::AirwayPointRecord;
use thrust::data::procedures::{resolve_procedures, ProcedureQuery};
#[allow(unused_imports)]
pub use thrust::data::procedures::{Constraint, ProcedureLeg, ProcedureRecord};

/// The procedures of a resolver.
#[derive(Clone, Debug, Default)]
pub(crate) struct Procedures {
    pub records: Vec<ProcedureRecord>,
}

impl Procedures {
    pub fn new(mut records: Vec<ProcedureRecord>) -> Self {
        thrust::data::procedures::fill_database_designators(records.iter_mut());
        Procedures { records }
    }

    /// All the procedures of a kind (`SID`, `STAR`) and designator, at an
    /// airport, for a runway, joined with a transition, each when given.
    pub fn resolve(
        &self,
        kind: &str,
        designator: &str,
        airport: Option<&str>,
        runway: Option<&str>,
        transition: Option<&str>,
    ) -> Vec<ProcedureRecord> {
        let query = ProcedureQuery {
            designator,
            kind: Some(kind),
            airport,
            runway,
            transition,
        };
        resolve_procedures(&self.records, &query)
    }

    /// The points of the first procedure of a designator, with their
    /// positions, to expand a route.
    pub fn points(&self, kind: &str, designator: &str) -> Option<Vec<AirwayPointRecord>> {
        let record = self.resolve(kind, designator, None, None, None).into_iter().next()?;
        let points = record
            .legs
            .iter()
            .filter_map(|leg| {
                let fix = leg.fix.clone()?;
                Some(AirwayPointRecord {
                    code: fix.clone(),
                    raw_code: fix,
                    kind: leg.fix_kind.clone().unwrap_or_else(|| "fix".to_string()),
                    latitude: leg.latitude?,
                    longitude: leg.longitude?,
                })
            })
            .collect();
        Some(points)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(designator: &str, runways: &[&str]) -> ProcedureRecord {
        ProcedureRecord {
            kind: "SID".to_string(),
            designator: designator.to_string(),
            airport: Some("ZBTJ".to_string()),
            runways: runways.iter().map(|r| r.to_string()).collect(),
            source: "aiploader".to_string(),
            legs: vec![ProcedureLeg {
                sequence: 1,
                fix: Some("BOTPU".to_string()),
                latitude: Some(40.0),
                longitude: Some(117.0),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn all_matches_and_runway_filter() {
        let procedures = Procedures::new(vec![record("BOTPU3T", &["34L"]), record("BOTPU3T", &["34R"])]);
        assert_eq!(procedures.resolve("SID", "botpu3t", None, None, None).len(), 2);
        let one = procedures.resolve("SID", "BOTPU3T", Some("ZBTJ"), Some("34L"), None);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].runways, ["34L"]);
        assert!(procedures.resolve("STAR", "BOTPU3T", None, None, None).is_empty());
        assert_eq!(procedures.points("SID", "BOTPU3T").unwrap()[0].code, "BOTPU");
    }

    #[test]
    fn short_and_long_designators() {
        let mut oshima = record("OSHIMA1A", &["34L"]);
        oshima.database_designator = Some("XAC1A".to_string());
        let procedures = Procedures::new(vec![record("IDKEX5Y", &["36L"]), oshima]);
        // derived by the rule of ARINC 424 when the source has one name
        assert_eq!(procedures.records[0].database_designator.as_deref(), Some("IDKE5Y"));
        for (asked, published) in [("IDKE5Y", "IDKEX5Y"), ("idkex5y", "IDKEX5Y"), ("XAC1A", "OSHIMA1A")] {
            let found = procedures.resolve("SID", asked, Some("ZBTJ"), None, None);
            assert_eq!(found.len(), 1, "{asked}");
            assert_eq!(found[0].designator, published);
        }
        assert_eq!(procedures.points("SID", "XAC1A").unwrap()[0].code, "BOTPU");
    }
}
