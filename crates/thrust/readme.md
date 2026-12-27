# traffic-thrust

`traffic-thrust` is the core Rust crate for navigation-data parsing and
resolution used by the Python and WASM layers of this repository.

## Capabilities

- FAA:
  - ArcGIS OpenData dataset parsing
  - NASR cycle zip parsing (field15-oriented entities)
  - NAT bulletin parsing
- AIXM 5.1.1 (`data::core::aixm51`, formerly `data::core::aixm`, still an
  alias): airports, points, routes, airspaces (with
  arcs and circles) and procedures, from any source of AIXM documents:
  - EUROCONTROL (`data::eurocontrol::aixm`): a directory of zip files, one per
    feature type (`Route.BASELINE.zip`)
  - AIP data set of China (`data::eaipchina`): the zip archive of an AIRAC
    cycle as downloaded (`CN_AIP-DS_EFF202611251600_AIRAC2612_V0.zip`), or a
    directory of such archives (selection by date)
- AIXM 4.5 (`data::core::aixm45`): airports, points, navaids, routes and
  airspaces (arcs, circles, borders followed, parts and layers merged) of an
  AIXM 4.5 snapshot, as an aiploader `Edition`:
  - SIA France (`data::sia_france`): the export of the database of the SIA
    as downloaded (`export_xml_bd_sia_2026-11-26-v03.zip`), or a folder of
    exports (in it or one sub-folder per cycle; highest version of a cycle;
    selection by date); `AirwayDatabase::from_sia_france`. The airspaces
    defined by a point only (model flying, parachuting…) have a `point`
    and no polygon; self-intersecting rings are flagged
    (`Volume::self_intersecting`)
- EUROCONTROL:
  - DDR parsing (directory or zip archive input)
- aiploader (`data::aiploader`): the archives of national AIPs not published
  in AIXM, one per country and edition (`<root>/<region>/<country>/<YYYY-MM-DD>.tar.zst`):
  points, airports, routes and procedures (`AirwayDatabase::from_aiploader`),
  and airspaces (`airspaces_at`, `Airspace::to_aixm` for the airspaces of the
  AIXM sources; limits in flight levels with `Volume::lower_flight_level`,
  heights above the surface taken as altitudes)

All the collections of files (EUROCONTROL cycles, archives of China,
exports of the SIA, NASR files, aiploader editions) select the edition in
effect at a date with the same rule, `data::airac::select`: the latest one
effective at or before the date (its highest version), else the earliest one.

## Feature flags

- `net`: enables the explicit downloads (`download_nasr`, `download_faa_arcgis`) and fetches (`fetch_faa_*`, `fetch_faa_nat`), disabled by default
- `rest`: optional HTTP server examples

## Build and test

```bash
cargo check -p traffic-thrust
cargo clippy -p traffic-thrust --all-features --all-targets -- -D warnings
cargo test -p traffic-thrust --all-targets --features net
```

The tests on real data (`tests/external_data.rs`) read `AIRAC_DATA`, the folder of the AIRAC data sets, one sub-folder per
source: `faa_arcgis/` (`faa_airports.json`…), `faa_nasr/`
(`28DaySubscription_Effective_*.zip`, the latest one is used),
`eurocontrol_aixm/AIRAC_2413/`, `eurocontrol_ddr/` (the DDR zip of
AIRAC 2111), `eaipchina/`, `aiploader/`, `sia_france/`. It is read from the
environment or from the `.env` file of the workspace (Rust, TypeScript). A
test is skipped when its data is missing (the TypeScript tests fail); with
`AIRAC_TEST_DOWNLOAD=1`, the FAA data missing are downloaded there first
(`net` feature for Rust).

Nothing is downloaded implicitly and thrust has no default data folder:
`data::faa::nasr::download_nasr(folder, airac)` and
`data::faa::arcgis::download_faa_arcgis(folder)` (feature `net`) write into
the folder given; the readers take a file (or bytes), the collections a
folder (`NasrFiles::open(folder)`, then `list()`, `at(when)`, `latest()`).
