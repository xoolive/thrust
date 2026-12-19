# traffic-thrust

`traffic-thrust` is the core Rust crate for navigation-data parsing and
resolution used by the Python and WASM layers of this repository.

## Capabilities

- FAA:
  - ArcGIS OpenData dataset parsing
  - NASR cycle zip parsing (field15-oriented entities)
  - NAT bulletin parsing
- AIXM 5.1.1 (`data::core::aixm`): airports, points, routes, airspaces (with
  arcs and circles) and procedures, from any source of AIXM documents:
  - EUROCONTROL (`data::eurocontrol::aixm`): a directory of zip files, one per
    feature type (`Route.BASELINE.zip`)
  - AIP data set of China (`data::eaipchina`): the zip archive of an AIRAC
    cycle as downloaded (`CN_AIP-DS_EFF202611251600_AIRAC2612_V0.zip`), or a
    directory of such archives (selection by date)
- EUROCONTROL:
  - DDR parsing (directory or zip archive input)

## Feature flags

- `net`: enables network fallback fetch logic (disabled by default)
- `rest`: optional HTTP server examples

## Build and test

```bash
cargo check -p traffic-thrust
cargo clippy -p traffic-thrust --all-features --all-targets -- -D warnings
cargo test -p traffic-thrust --all-targets --features net
```
