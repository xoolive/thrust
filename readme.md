# thrust

`thrust` is the Rust acceleration layer behind
[`traffic`](https://github.com/xoolive/traffic), with Python bindings and
WASM bindings for browser/Node use-cases.

## Repository layout

- `crates/thrust`: core Rust crate (`traffic-thrust`) for FAA and EUROCONTROL parsing.
- `python`: Python package (`thrust`) built with maturin (`thrust.core` extension module).
- `crates/thrust-wasm`: WASM crate and npm packaging pipeline.

## Highlights

- File formats: AIXM 4.5 and 5.1, ARINC 424 (`data/core/arinc424.rs`), the
  native files of X-Plane 11 (fixes, navaids, airways, CIFP).
- FAA support:
  - ArcGIS OpenData datasets (airports, navaids, fixes, ATS routes,
    airspaces), as GeoJSON or compressed with Zstandard (`.json.zst`)
  - NASR field15 extraction from cycle zip files
  - CIFP (ARINC 424): SIDs, STARs and approaches with their transitions
  - NAT bulletin parsing
- EUROCONTROL support:
  - AIXM baseline datasets
  - DDR datasets from either folder paths or direct zip archives
- Other AIRAC sources: the AIXM export of the SIA (France), the eAIP data
  set of China, the archives of
  [aiploader](https://github.com/open-aviation/aiploader)
  (`<region>/<country>/<date>.tar.zst`), the navigation data of X-Plane
  (used last, to complete the official sources).
- `open_aixm`: the AIXM data sets some countries publish (Germany, Spain,
  the United Kingdom, Georgia…), `<country>/AIRAC_<cycle>/` as those of
  EUROCONTROL, in Rust, Python (`AiracSources(open_aixm=…)`) and WASM
  (`EurocontrolResolver.fromOpenAixm`).
- `AiracSources`: the sources of an `AIRAC_DATA` folder in effect at a date,
  merged: navaids, airports (with their kind: airport, heliport, landing
  site), procedures, and the routes of field 15 (SIDs and STARs joined with
  the transition named in the route); the DDR data sets of EUROCONTROL for
  the cycles the AIXM data sets miss; countries of aiploader or
  `open_aixm` left out on demand (`exclude_countries`).
- Multi-language distribution:
  - PyPI wheels via `.github/workflows/wheels.yml`
  - npm package (`thrust-wasm`) via `.github/workflows/npm.yml`

## Releasing

Release versions are defined by the workspace version in `Cargo.toml` and
must be published as matching `vX.Y.Z` tags. After the version bump is merged
to `master`, pushing the tag runs the full maturin matrix and then:

- verifies the tag and distribution versions match;
- verifies CPython 3.11–3.14 Linux wheels exist;
- creates a GitHub Release containing all wheels and the source distribution;
- publishes all artifacts to PyPI.

The workflow is rerunnable if an upload is interrupted. Do not reuse a
published version: PyPI releases are immutable.

## Local development

Rust checks:

```bash
cargo fmt --all
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo test --workspace --all-targets --features traffic-thrust/net
```

Python checks:

```bash
cd python
uv sync --dev
uv run ruff check .
uv run ty check thrust
uv run pytest tests
```

Test data (Rust, Python and TypeScript tests): `AIRAC_DATA`, the folder of the AIRAC data sets, one sub-folder per
source: `faa_arcgis/` (`faa_airports.json` or `.json.zst`…), `faa_cifp/` (`CIFP_*.zip`), `faa_nasr/`
(`28DaySubscription_Effective_*.zip`, the latest one is used),
`eurocontrol_aixm/AIRAC_2413/`, `eurocontrol_ddr/` (the DDR zip of
AIRAC 2111), `eaipchina/`, `aiploader/`, `sia_france/`, `xplane/`. It is read from the
environment or from the `.env` file of the workspace (Rust, TypeScript). A
test is skipped when its data is missing (the TypeScript tests fail); with
`AIRAC_TEST_DOWNLOAD=1`, the FAA data missing are downloaded there first
(`net` feature for Rust).

WASM packaging:

```bash
cd crates/thrust-wasm
just pkg
```
