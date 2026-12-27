//! The AIRAC data of several providers, selected for a date and merged
//! (`thrust::data::sources::AiracSources`).

use pyo3::{exceptions::PyOSError, prelude::*, types::PyDict};
use std::path::PathBuf;
use thrust::data::sources;

use crate::airports::AirportRecord;
use crate::navpoints::{records, NavpointRecord};
use crate::procedures::ProcedureRecord;

fn os_error(e: impl std::fmt::Display) -> PyErr {
    PyOSError::new_err(e.to_string())
}

type Setter = fn(&mut sources::AiracSources, PathBuf);

/// The AIRAC data of several providers, each given by its path (a file or
/// a folder of files, one per cycle): `eurocontrol` (AIXM), `eaipchina`,
/// `aiploader`, `nasr`, `sia_france`, `faa_cifp`, `faa_arcgis`,
/// `xplane`, `open_aixm` (the AIXM data sets some countries publish,
/// `<country>/AIRAC_2613/`, as those of EUROCONTROL) and `eurocontrol_ddr`
/// (the DDR data sets, used before the AIXM ones for a cycle these miss). For a date (`when`, the latest data if None), the data in
/// effect of each provider are read on first use, then kept, and merged:
/// the navigation points (`navaids()`: one record per point, the official
/// sources first, completed by the others; X-Plane only completes the
/// frequencies), the airports (`airports()`), the SIDs, STARs and
/// approaches (`procedures()`, those of X-Plane with an airport only), and
/// the database of the routes in field 15 (`database()`).
#[pyclass]
pub struct AiracSources(sources::AiracSources);

#[pymethods]
impl AiracSources {
    #[new]
    #[pyo3(signature = (*, eurocontrol=None, eaipchina=None, aiploader=None, nasr=None, sia_france=None, faa_cifp=None, faa_arcgis=None, xplane=None, open_aixm=None, eurocontrol_ddr=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        eurocontrol: Option<PathBuf>,
        eaipchina: Option<PathBuf>,
        aiploader: Option<PathBuf>,
        nasr: Option<PathBuf>,
        sia_france: Option<PathBuf>,
        faa_cifp: Option<PathBuf>,
        faa_arcgis: Option<PathBuf>,
        xplane: Option<PathBuf>,
        open_aixm: Option<PathBuf>,
        eurocontrol_ddr: Option<PathBuf>,
    ) -> Self {
        let mut inner = sources::AiracSources::new();
        let paths = [
            eurocontrol,
            eaipchina,
            aiploader,
            nasr,
            sia_france,
            faa_cifp,
            faa_arcgis,
            xplane,
            open_aixm,
            eurocontrol_ddr,
        ];
        let setters: [Setter; 10] = [
            sources::AiracSources::set_eurocontrol,
            sources::AiracSources::set_eaipchina,
            sources::AiracSources::set_aiploader,
            sources::AiracSources::set_nasr,
            sources::AiracSources::set_sia_france,
            sources::AiracSources::set_cifp,
            sources::AiracSources::set_arcgis,
            sources::AiracSources::set_xplane,
            sources::AiracSources::set_open_aixm,
            sources::AiracSources::set_eurocontrol_ddr,
        ];
        for (path, set) in paths.into_iter().zip(setters) {
            if let Some(path) = path {
                set(&mut inner, path);
            }
        }
        AiracSources(inner)
    }

    /// Leave out the countries of a provider by folder (`label`:
    /// `aiploader` or `open_aixm`; `countries`: the names of the folders,
    /// `china`, `uk`), an empty list to take them all again.
    fn exclude_countries(&mut self, label: &str, countries: Vec<String>) {
        self.0.set_excluded_countries(label, countries);
    }

    /// The data of each provider for a date: `family`, `label` (the source
    /// of the records), `path`, `airac`, and `exact` (false when the data
    /// in effect at the date are missing, and the closest ones are used).
    #[pyo3(signature = (when=None))]
    fn select<'py>(&self, py: Python<'py>, when: Option<&Bound<'py, PyAny>>) -> PyResult<Vec<Bound<'py, PyDict>>> {
        let when = crate::airac::when_arg(when)?;
        let selected = self.0.select(when).map_err(os_error)?;
        selected
            .into_iter()
            .map(|s| {
                let d = PyDict::new(py);
                d.set_item("family", s.family)?;
                d.set_item("label", s.label)?;
                d.set_item("path", s.path.to_string_lossy().to_string())?;
                d.set_item("airac", s.airac)?;
                d.set_item("exact", s.exact)?;
                Ok(d)
            })
            .collect()
    }

    /// The database of the providers at a date, merged, to resolve the
    /// routes in field 15 (see `thrust.core.field15.AiracDatabase`): X-Plane
    /// as the source of last resort, the open data portal of the FAA apart.
    #[pyo3(signature = (when=None))]
    fn database(&self, when: Option<&Bound<'_, PyAny>>) -> PyResult<crate::field15::AiracDatabase> {
        let when = crate::airac::when_arg(when)?;
        let database = self.0.database(when).map_err(os_error)?;
        Ok(crate::field15::AiracDatabase::from_database((*database).clone()))
    }

    /// The navigation points of the providers at a date, merged.
    #[pyo3(signature = (when=None))]
    fn navaids(&self, when: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<NavpointRecord>> {
        let when = crate::airac::when_arg(when)?;
        Ok(records(self.0.navaids(when).map_err(os_error)?))
    }

    /// The navigation points (fixes and navaids) of the providers at a
    /// date whose code starts with `prefix` (case ignored), merged: to look
    /// one up by its first letters.
    #[pyo3(signature = (prefix, when=None))]
    fn navpoints_starting(&self, prefix: &str, when: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<NavpointRecord>> {
        let when = crate::airac::when_arg(when)?;
        Ok(records(self.0.navpoints_starting(prefix, when).map_err(os_error)?))
    }

    /// The airports of the providers at a date, merged: one per ICAO code
    /// and place, the official position first, its missing fields completed
    /// by the other sources.
    #[pyo3(signature = (when=None))]
    fn airports(&self, when: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<AirportRecord>> {
        let when = crate::airac::when_arg(when)?;
        let airports = self.0.airports(when).map_err(os_error)?;
        Ok(airports.into_iter().map(Into::into).collect())
    }

    /// The SIDs, STARs and approaches of the providers at a date (of an airport if
    /// given; X-Plane only with an airport), the transitions apart.
    #[pyo3(signature = (when=None, airport=None))]
    fn procedures(&self, when: Option<&Bound<'_, PyAny>>, airport: Option<&str>) -> PyResult<Vec<ProcedureRecord>> {
        let when = crate::airac::when_arg(when)?;
        let found = self.0.procedures(when, airport).map_err(os_error)?;
        Ok(found.into_iter().map(ProcedureRecord).collect())
    }

    /// The procedures of a designator at a date, of a kind (`SID`, `STAR`,
    /// `APPROACH`), at an airport, for a runway, joined with a transition,
    /// each when given: all of them, from all the providers (see
    /// `thrust.procedures`; those of X-Plane without airport too).
    #[pyo3(signature = (designator, kind=None, airport=None, runway=None, transition=None, when=None))]
    fn resolve_procedure(
        &self,
        designator: &str,
        kind: Option<&str>,
        airport: Option<&str>,
        runway: Option<&str>,
        transition: Option<&str>,
        when: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Vec<ProcedureRecord>> {
        let when = crate::airac::when_arg(when)?;
        let query = thrust::data::procedures::ProcedureQuery {
            designator,
            kind,
            airport,
            runway,
            transition,
        };
        let found = self.0.resolve_procedures(when, &query).map_err(os_error)?;
        Ok(found.into_iter().map(ProcedureRecord).collect())
    }
}
