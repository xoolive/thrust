# thrust

`thrust` is the Python package exposing Rust-powered parsers and resolvers used
by [`traffic`](https://github.com/xoolive/traffic).

It is installable on its own, but its primary role is to provide optimized
backends for `traffic`.

## What it provides

- Field15 parsing and resolution helpers.
- FAA sources (ArcGIS/NASR adapters).
- AIXM source adapters (`AixmAirportsSource`, `AixmNavpointsSource`,
  `AixmAirwaysSource`, `AixmAirspacesSource`, `AiracDatabase`): a directory of
  EUROCONTROL zip files, an archive of the AIP data set of China, or a
  directory of such archives (with an optional `when` to select the cycle).
  `AiracDatabase.merge()` adds another database, to resolve routes that
  cross several data sets (EUROCONTROL and China).
- EUROCONTROL DDR source adapters.
- SIA France source adapters (`SiaFranceAirportsSource`,
  `SiaFranceNavpointsSource`, `SiaFranceAirwaysSource`,
  `SiaFranceAirspacesSource`, `AiracDatabase.from_sia_france`,
  `thrust.airac.sia_france_exports`): an export of the SIA
  (`export_xml_bd_sia_*.zip`, AIXM 4.5) or a folder of exports, with an
  optional `when`. The airspaces defined by a point only have a `point`
  (and `radius` if published) and no `coordinates`.
- `when` is a `datetime` (naive: UTC), a `date` or a string everywhere.
- aiploader source adapters (`AiploaderAirportsSource`,
  `AiploaderNavpointsSource`, `AiploaderAirwaysSource`,
  `AiploaderAirspacesSource`): a folder of archives of aiploader
  (`<root>/<country>/<YYYY-MM-DD>.tar.zst`), with an optional `when` and
  `country`.
- Time/interval utilities backed by Rust extension functions.

## Install (local editable)

```bash
cd python
uv sync --dev
```

## Run tests

```bash
cd python
uv run pytest tests
```

The EUROCONTROL and FAA tests read `AIRAC_DATA`, the folder of the AIRAC data sets, one sub-folder per
source: `faa_arcgis/` (`faa_airports.json`…), `faa_nasr/`
(`28DaySubscription_Effective_*.zip`, the latest one is used),
`eurocontrol_aixm/AIRAC_2413/`, `eurocontrol_ddr/` (the DDR zip of
AIRAC 2111), `eaipchina/`, `aiploader/`, `sia_france/`. It is read from the
environment or from the `.env` file of the workspace (Rust, TypeScript). A
test is skipped when its data is missing (the TypeScript tests fail); with
`AIRAC_TEST_DOWNLOAD=1`, the FAA data missing are downloaded there first
(`net` feature for Rust).

## Type/lint checks

```bash
cd python
uv run ruff check .
uv run ty check thrust tests thrust/core.pyi
```

## Related projects

- Python orchestration layer: <https://github.com/xoolive/traffic>
- Rust/WASM source repo: <https://github.com/xoolive/thrust>
