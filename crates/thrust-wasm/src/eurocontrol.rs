use std::collections::{HashMap, HashSet};

use thrust::data::core::aixm51::AixmSource;
use thrust::data::eaipchina::EaipChinaArchive;
use thrust::data::eurocontrol::aixm::EurocontrolAixmBytes;
use thrust::data::eurocontrol::ddr::records::DdrFiles;
use thrust::data::records::{aixm_records, edition_records, Records};

use crate::procedures::{ProcedureRecord, Procedures};
use wasm_bindgen::prelude::*;

use crate::models::{
    normalize_airway_name, AirportRecord, AirspaceCompositeRecord, AirspaceLayerRecord, AirspaceRecord, AirwayRecord,
    NavpointRecord,
};

/// The content of the files of the navigation data of X-Plane, each when
/// given.
#[derive(Debug, Default, serde::Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub(crate) struct XPlaneFilesInput {
    /// `earth_fix.dat`
    pub fix: Option<String>,
    /// `earth_nav.dat`
    pub nav: Option<String>,
    /// `earth_awy.dat`
    pub awy: Option<String>,
    /// The files of procedures, by airport (`LFBO`: the content of
    /// `CIFP/LFBO.dat`)
    pub cifp: Option<std::collections::HashMap<String, String>>,
}

fn js_error(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

fn compose_airspace(records: Vec<AirspaceRecord>) -> Option<AirspaceCompositeRecord> {
    let first = records.first()?;
    let designator = first.designator.clone();
    let source = first.source.clone();
    let name = records.iter().find_map(|r| r.name.clone());
    let type_ = records.iter().find_map(|r| r.type_.clone());
    let layers = records
        .into_iter()
        .map(|r| AirspaceLayerRecord {
            lower: r.lower,
            upper: r.upper,
            coordinates: r.coordinates,
            point: r.point,
            radius: r.radius,
        })
        .collect();

    Some(AirspaceCompositeRecord {
        designator,
        name,
        type_,
        layers,
        source,
    })
}

#[wasm_bindgen]
pub struct EurocontrolResolver {
    airports: Vec<AirportRecord>,
    navaids: Vec<NavpointRecord>,
    airways: Vec<AirwayRecord>,
    airspaces: Vec<AirspaceRecord>,
    airport_index: HashMap<String, Vec<usize>>,
    navaid_index: HashMap<String, Vec<usize>>,
    airway_index: HashMap<String, Vec<usize>>,
    procedures: Procedures,
    airspace_index: HashMap<String, Vec<usize>>,
}

/// The files of an AIXM data set of a country, read as those of
/// EUROCONTROL, the records labelled `open_aixm`.
struct OpenAixmBytes(EurocontrolAixmBytes);

impl AixmSource for OpenAixmBytes {
    fn has(&self, feature: &str) -> bool {
        self.0.has(feature)
    }

    fn read(
        &self,
        feature: &str,
        f: &mut dyn FnMut(&mut dyn std::io::BufRead) -> Result<(), thrust::error::ThrustError>,
    ) -> Result<(), thrust::error::ThrustError> {
        self.0.read(feature, f)
    }

    fn label(&self) -> &str {
        thrust::data::sources::OPEN_AIXM
    }
}

#[wasm_bindgen]
impl EurocontrolResolver {
    /// Place the named points of oceanic tracks (from `parseFaaNat`,
    /// `parseNat`, etc.) with the navigation points of this resolver.
    #[wasm_bindgen(js_name = resolveTracks, unchecked_return_type = "OceanicTrack[]")]
    pub fn resolve_tracks(
        &self,
        #[wasm_bindgen(unchecked_param_type = "OceanicTrack[]")] tracks: JsValue,
    ) -> Result<JsValue, JsValue> {
        crate::oceanic::resolve_tracks(tracks, &self.navaid_index, &self.navaids)
    }

    /// A resolver from a folder of EUROCONTROL AIXM files
    /// (`AirportHeliport.BASELINE.zip`…, by file name): its airports,
    /// navaids, designated points, routes, and airspaces when
    /// `Airspace.BASELINE.zip` is there.
    #[wasm_bindgen(constructor)]
    pub fn new(
        #[wasm_bindgen(unchecked_param_type = "Record<string, Uint8Array>")] aixm_folder: JsValue,
    ) -> Result<EurocontrolResolver, JsValue> {
        let files: HashMap<String, Vec<u8>> = serde_wasm_bindgen::from_value(aixm_folder).map_err(js_error)?;
        Self::from_aixm(&EurocontrolAixmBytes { files })
    }

    /// A resolver from an archive of the AIP data set of China (AIXM 5.1.1),
    /// e.g. `CN_AIP-DS_EFF202611251600_AIRAC2612_V0.zip`, as downloaded: its
    /// airports, navaids (with the frequencies and channels of their VOR,
    /// DME, NDB equipment), designated points, routes and airspaces.
    #[wasm_bindgen(js_name = fromEaipChinaArchive)]
    pub fn from_eaipchina_archive(file_name: String, archive: Vec<u8>) -> Result<EurocontrolResolver, JsValue> {
        Self::from_aixm(&EaipChinaArchive::from_bytes(&file_name, archive).map_err(js_error)?)
    }

    /// A resolver from an archive of aiploader (`france/2026-11-26.tar.zst`):
    /// its airports, points (navaids with their frequencies and channels,
    /// and fixes), routes, procedures (SID and STAR) and airspaces, one
    /// layer per volume, with limits in flight levels (heights above the
    /// surface as altitudes, `UNL` as undefined).
    #[wasm_bindgen(js_name = fromAiploaderArchive)]
    pub fn from_aiploader_archive(archive: Vec<u8>) -> Result<EurocontrolResolver, JsValue> {
        let edition = thrust::data::aiploader::read_bytes(&archive, None).map_err(js_error)?;
        Self::from_records(edition_records(&[&edition], "aiploader"))
    }

    /// A resolver from an export of the SIA (France,
    /// `export_xml_bd_sia_2026-11-26-v03.zip`, its name and content): its
    /// airports, points (navaids with their frequencies and channels, and
    /// fixes), routes and airspaces, one layer per volume (the airspaces
    /// defined by a point only have their `point` and no coordinates).
    #[wasm_bindgen(js_name = fromSiaFrance)]
    pub fn from_sia_france(file_name: String, export: Vec<u8>) -> Result<EurocontrolResolver, JsValue> {
        let edition = thrust::data::sia_france::SiaFranceExport::from_bytes(&file_name, export)
            .and_then(|e| e.edition())
            .map_err(js_error)?;
        Self::from_records(edition_records(&[&edition], thrust::data::sia_france::LABEL))
    }

    /// A resolver from the AIXM data set a country publishes, as those of
    /// EUROCONTROL (`open_aixm/uk/AIRAC_2613/`: `AirportHeliport.BASELINE.zip`…,
    /// by file name): its airports, navaids, designated points, routes and
    /// airspaces, of source `open_aixm`.
    #[wasm_bindgen(js_name = fromOpenAixm)]
    pub fn from_open_aixm(
        #[wasm_bindgen(unchecked_param_type = "Record<string, Uint8Array>")] aixm_folder: JsValue,
    ) -> Result<EurocontrolResolver, JsValue> {
        let files: HashMap<String, Vec<u8>> = serde_wasm_bindgen::from_value(aixm_folder).map_err(js_error)?;
        Self::from_aixm(&OpenAixmBytes(EurocontrolAixmBytes { files }))
    }

    /// A resolver from the navigation data of X-Plane (the content of
    /// `earth_fix.dat`, `earth_nav.dat`, `earth_awy.dat`, each when given):
    /// its fixes, navaids (NDB, VOR, ILS, LOC, GS, markers, DME, with their
    /// frequencies) and airways, of source `xplane`; and the SIDs and STARs
    /// of the files of procedures given (`cifp`: `CIFP/<ICAO>.dat` by
    /// airport), placed on these fixes and navaids, with their approaches.
    #[wasm_bindgen(js_name = fromXPlane)]
    pub fn from_xplane(
        #[wasm_bindgen(unchecked_param_type = "XPlaneFilesInput")] files: JsValue,
    ) -> Result<EurocontrolResolver, JsValue> {
        let files: XPlaneFilesInput = serde_wasm_bindgen::from_value(files).map_err(js_error)?;
        let mut data = thrust::data::xplane::XPlaneNavdata::from_texts(
            files.fix.as_deref(),
            files.nav.as_deref(),
            files.awy.as_deref(),
        );
        let cifp = files.cifp.unwrap_or_default();
        for (airport, text) in &cifp {
            data.add_cifp(airport, text);
        }
        let mut records = data.records();
        for airport in data.cifp_airports() {
            records
                .procedures
                .extend(data.procedures(&airport).map_err(js_error)?.iter().cloned());
        }
        Self::from_records(records)
    }

    /// A resolver from the CIFP of the FAA (the content of `FAACIFP18`):
    /// its airports, navaids and waypoints, and its SIDs, STARs and
    /// approaches with all the attributes of their legs, of source
    /// `faa_cifp`.
    #[wasm_bindgen(js_name = fromCifp)]
    pub fn from_cifp(text: &str) -> Result<EurocontrolResolver, JsValue> {
        Self::from_records(thrust::data::faa::cifp::Cifp::from_text(text).records())
    }

    /// A resolver from the files of a DDR data set (by key:
    /// `navpoints.nnpt`, `routes.routes`, `airports.arp`, `sectors.are`,
    /// `sectors.sls`, `sectors.spc`, `free_route.are`, `free_route.sls`; or
    /// by file name: `AIRAC_484E.nnpt`…): each table whose files are there,
    /// the airspaces with the collapsed sectors of the `.spc` file.
    #[wasm_bindgen(js_name = fromDdrFolder)]
    pub fn from_ddr_folder(
        #[wasm_bindgen(unchecked_param_type = "Record<string, string>")] ddr_folder: JsValue,
    ) -> Result<EurocontrolResolver, JsValue> {
        let files: HashMap<String, String> = serde_wasm_bindgen::from_value(ddr_folder).map_err(js_error)?;
        Self::from_records(DdrFiles::from_texts(files).records().map_err(js_error)?)
    }

    /// A resolver from a zip archive of a DDR data set (see `fromDdrFolder`).
    #[wasm_bindgen(js_name = fromDdrArchive)]
    pub fn from_ddr_archive(ddr_archive: Vec<u8>) -> Result<EurocontrolResolver, JsValue> {
        let files = DdrFiles::from_zip_bytes(&ddr_archive).map_err(js_error)?;
        Self::from_records(files.records().map_err(js_error)?)
    }

    fn from_aixm(source: &dyn AixmSource) -> Result<EurocontrolResolver, JsValue> {
        Self::from_records(aixm_records(source).map_err(js_error)?)
    }

    fn from_records(records: Records) -> Result<EurocontrolResolver, JsValue> {
        Self::build(
            records.airports.into_iter().map(Into::into).collect(),
            records.navaids.into_iter().map(Into::into).collect(),
            records.airways.into_iter().map(Into::into).collect(),
            records.airspaces.into_iter().map(Into::into).collect(),
            records.procedures,
        )
    }

    /// The layers of an airspace, by designator (or id).
    fn airspace(&self, designator: &str) -> Option<AirspaceCompositeRecord> {
        let records = self
            .airspace_index
            .get(&designator.to_uppercase())
            .into_iter()
            .flat_map(|indices| indices.iter().copied())
            .filter_map(|idx| self.airspaces.get(idx).cloned())
            .collect::<Vec<_>>();
        compose_airspace(records)
    }

    fn build(
        airports: Vec<AirportRecord>,
        mut navaids: Vec<NavpointRecord>,
        airways: Vec<AirwayRecord>,
        airspaces: Vec<AirspaceRecord>,
        procedures: Vec<ProcedureRecord>,
    ) -> Result<EurocontrolResolver, JsValue> {
        let mut seen = HashSet::new();
        navaids.retain(|n| {
            let key = format!(
                "{}|{}|{:.8}|{:.8}",
                n.code,
                n.point_type.as_deref().unwrap_or(""),
                n.latitude,
                n.longitude
            );
            seen.insert(key)
        });

        let mut airport_index: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, a) in airports.iter().enumerate() {
            airport_index.entry(a.code.clone()).or_default().push(i);
            if let Some(v) = &a.iata {
                airport_index.entry(v.clone()).or_default().push(i);
            }
            if let Some(v) = &a.icao {
                airport_index.entry(v.clone()).or_default().push(i);
            }
        }

        let mut navaid_index: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, n) in navaids.iter().enumerate() {
            navaid_index.entry(n.code.clone()).or_default().push(i);
        }

        let mut airway_index: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, a) in airways.iter().enumerate() {
            airway_index.entry(normalize_airway_name(&a.name)).or_default().push(i);
            airway_index.entry(a.name.to_uppercase()).or_default().push(i);
        }

        let mut airspace_index: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, a) in airspaces.iter().enumerate() {
            airspace_index.entry(a.designator.to_uppercase()).or_default().push(i);
            // and by id (`SIV TOULOUSE` in aiploader), but not the
            // elementary sectors of the collapsed sectors of DDR
            if let Some(id) =
                a.id.as_ref()
                    .filter(|id| a.source != "eurocontrol_ddr" && **id != a.designator)
            {
                airspace_index.entry(id.to_uppercase()).or_default().push(i);
            }
        }

        Ok(EurocontrolResolver {
            airports,
            navaids,
            airways,
            airspaces,
            airport_index,
            navaid_index,
            airway_index,
            procedures: Procedures::new(procedures),
            airspace_index,
        })
    }

    #[wasm_bindgen(unchecked_return_type = "AirportRecord[]")]
    pub fn airports(&self) -> Result<JsValue, JsValue> {
        serde_wasm_bindgen::to_value(&self.airports).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    #[wasm_bindgen(unchecked_return_type = "NavpointRecord[]")]
    pub fn fixes(&self) -> Result<JsValue, JsValue> {
        serde_wasm_bindgen::to_value(&crate::models::of_kind(&self.navaids, "fix"))
            .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    #[wasm_bindgen(unchecked_return_type = "NavpointRecord[]")]
    pub fn navaids(&self) -> Result<JsValue, JsValue> {
        serde_wasm_bindgen::to_value(&crate::models::of_kind(&self.navaids, "navaid"))
            .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    #[wasm_bindgen(unchecked_return_type = "AirwayRecord[]")]
    pub fn airways(&self) -> Result<JsValue, JsValue> {
        serde_wasm_bindgen::to_value(&self.airways).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    #[wasm_bindgen(unchecked_return_type = "AirspaceCompositeRecord[]")]
    pub fn airspaces(&self) -> Result<JsValue, JsValue> {
        // by designator (not by id)
        let mut grouped: std::collections::BTreeMap<String, Vec<AirspaceRecord>> = Default::default();
        for a in &self.airspaces {
            grouped.entry(a.designator.to_uppercase()).or_default().push(a.clone());
        }
        let rows = grouped.into_values().filter_map(compose_airspace).collect::<Vec<_>>();
        serde_wasm_bindgen::to_value(&rows).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    #[wasm_bindgen(unchecked_return_type = "AirportRecord | undefined")]
    pub fn resolve_airport(&self, code: String) -> Result<JsValue, JsValue> {
        let key = code.to_uppercase();
        let item = self
            .airport_index
            .get(&key)
            .and_then(|idx| idx.first().copied())
            .and_then(|i| self.airports.get(i))
            .cloned();
        serde_wasm_bindgen::to_value(&item).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    #[wasm_bindgen(unchecked_return_type = "NavpointRecord | undefined")]
    pub fn resolve_fix(&self, code: String) -> Result<JsValue, JsValue> {
        let item = crate::models::find_kind(&self.navaid_index, &self.navaids, &code, "fix");
        serde_wasm_bindgen::to_value(&item).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    #[wasm_bindgen(unchecked_return_type = "NavpointRecord | undefined")]
    pub fn resolve_navaid(&self, code: String) -> Result<JsValue, JsValue> {
        let item = crate::models::find_kind(&self.navaid_index, &self.navaids, &code, "navaid");
        serde_wasm_bindgen::to_value(&item).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    #[wasm_bindgen(unchecked_return_type = "AirwayRecord | undefined")]
    pub fn resolve_airway(&self, name: String) -> Result<JsValue, JsValue> {
        let key = normalize_airway_name(&name);
        let item = self
            .airway_index
            .get(&key)
            .and_then(|idx| idx.first().copied())
            .and_then(|i| self.airways.get(i))
            .cloned();
        serde_wasm_bindgen::to_value(&item).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// The SIDs and STARs, with their legs.
    #[wasm_bindgen(unchecked_return_type = "ProcedureRecord[]")]
    pub fn procedures(&self) -> Result<JsValue, JsValue> {
        serde_wasm_bindgen::to_value(&self.procedures.records).map_err(js_error)
    }

    /// The SIDs of a designator (`BOTPU3T`), at an airport, for a runway
    /// (`34L`; the procedures of unknown runways are kept), joined with a
    /// transition, each when given: all of them, one per variant.
    #[wasm_bindgen(unchecked_return_type = "ProcedureRecord[]")]
    pub fn resolve_sid(
        &self,
        name: String,
        airport: Option<String>,
        runway: Option<String>,
        transition: Option<String>,
    ) -> Result<JsValue, JsValue> {
        let items = self.procedures.resolve(
            thrust::data::procedures::SID,
            &name,
            airport.as_deref(),
            runway.as_deref(),
            transition.as_deref(),
        );
        serde_wasm_bindgen::to_value(&items).map_err(js_error)
    }

    /// The STARs of a designator (see `resolve_sid`).
    #[wasm_bindgen(unchecked_return_type = "ProcedureRecord[]")]
    pub fn resolve_star(
        &self,
        name: String,
        airport: Option<String>,
        runway: Option<String>,
        transition: Option<String>,
    ) -> Result<JsValue, JsValue> {
        let items = self.procedures.resolve(
            thrust::data::procedures::STAR,
            &name,
            airport.as_deref(),
            runway.as_deref(),
            transition.as_deref(),
        );
        serde_wasm_bindgen::to_value(&items).map_err(js_error)
    }

    /// The approaches of an identifier (ARINC 424: `I25L`, from the CIFP or
    /// X-Plane), with their missed approach (legs flagged `missed`; see
    /// `resolve_sid`).
    #[wasm_bindgen(unchecked_return_type = "ProcedureRecord[]")]
    pub fn resolve_approach(
        &self,
        name: String,
        airport: Option<String>,
        runway: Option<String>,
        transition: Option<String>,
    ) -> Result<JsValue, JsValue> {
        let items = self.procedures.resolve(
            thrust::data::procedures::APPROACH,
            &name,
            airport.as_deref(),
            runway.as_deref(),
            transition.as_deref(),
        );
        serde_wasm_bindgen::to_value(&items).map_err(js_error)
    }

    #[wasm_bindgen(unchecked_return_type = "AirspaceCompositeRecord | undefined")]
    pub fn resolve_airspace(&self, designator: String) -> Result<JsValue, JsValue> {
        serde_wasm_bindgen::to_value(&self.airspace(&designator)).map_err(js_error)
    }

    /// Parse and resolve a raw ICAO field 15 route string into a sequence of geographic segments.
    ///
    /// Returns a JS array of `{ start, end, name? }` objects where `start` and `end` are
    /// `{ latitude, longitude, name?, kind? }` resolved geographic points.
    ///
    /// Points are resolved against the resolver's navaid/airport indices. Airways are expanded
    /// to their constituent waypoints. Direct (DCT) segments connect the previous resolved point
    /// to the next one. SID/STAR designators are expanded with the points of their first variant.
    #[wasm_bindgen(js_name = enrichRoute, unchecked_return_type = "RouteSegment[]")]
    pub fn enrich_route(&self, route: String) -> Result<JsValue, JsValue> {
        use crate::field15::ResolvedPoint as WasmPoint;
        use crate::field15::RouteSegment;
        use thrust::data::field15::{Connector, Field15Element, Field15Parser, Point};

        let elements = Field15Parser::parse(&route);
        let mut segments: Vec<RouteSegment> = Vec::new();
        let mut last_point: Option<WasmPoint> = None;
        // When we encounter an airway connector we store it here together with
        // the entry point so we can slice correctly once the exit point is known.
        let mut pending_airway: Option<(String, WasmPoint)> = None;
        let mut current_connector: Option<String> = None;
        let mut current_segment_type: Option<String> = None;

        let resolve_code = |code: &str| -> Option<WasmPoint> {
            let key = code.split('/').next().unwrap_or(code).trim().to_uppercase();
            if let Some(idx) = self.airport_index.get(&key).and_then(|v| v.first()) {
                if let Some(a) = self.airports.get(*idx) {
                    return Some(WasmPoint {
                        latitude: a.latitude,
                        longitude: a.longitude,
                        name: Some(a.code.clone()),
                        kind: Some("airport".to_string()),
                    });
                }
            }
            if let Some(idx) = self.navaid_index.get(&key).and_then(|v| v.first()) {
                if let Some(n) = self.navaids.get(*idx) {
                    return Some(WasmPoint {
                        latitude: n.latitude,
                        longitude: n.longitude,
                        name: Some(n.code.clone()),
                        kind: Some(n.kind.clone()),
                    });
                }
            }
            None
        };

        // Expand a pending airway from `entry` to `exit` using the airway's point list.
        // Finds entry and exit by name, then walks forward or backward between them.
        // Returns true if expansion succeeded; false means the caller should fall back
        // to a direct segment labelled with the airway name.
        let expand_airway =
            |airway_name: &str, entry: &WasmPoint, exit: &WasmPoint, segs: &mut Vec<RouteSegment>| -> bool {
                let key = crate::models::normalize_airway_name(airway_name);
                let entry_name = entry.name.as_deref().unwrap_or("").to_uppercase();
                let exit_name = exit.name.as_deref().unwrap_or("").to_uppercase();

                // An airway may come in several parts (disjoint sections with
                // the same name, or branches): use the part with both points.
                let found = self.airway_index.get(&key).into_iter().flatten().find_map(|i| {
                    let pts = &self.airways.get(*i)?.points;
                    let from = pts.iter().position(|p| p.code.to_uppercase() == entry_name)?;
                    let to = pts.iter().position(|p| p.code.to_uppercase() == exit_name)?;
                    Some((pts, from, to))
                });
                let (pts, from, to) = match found {
                    Some(found) => found,
                    None => return false, // no part of the airway with both endpoints
                };

                // Build the slice going forward or backward.
                let slice: Vec<&crate::models::AirwayPointRecord> = if from <= to {
                    pts[from..=to].iter().collect()
                } else {
                    pts[to..=from].iter().rev().collect()
                };

                if slice.len() < 2 {
                    return false;
                }

                // The first point in the slice IS the entry — use the already-resolved
                // entry WasmPoint so coordinates are consistent with what we already emitted.
                let mut prev = entry.clone();
                for pt in &slice[1..] {
                    let next = WasmPoint {
                        latitude: pt.latitude,
                        longitude: pt.longitude,
                        name: Some(pt.code.clone()),
                        kind: Some(pt.kind.clone()),
                    };
                    segs.push(RouteSegment {
                        start: prev,
                        end: next.clone(),
                        name: Some(airway_name.to_string()),
                        segment_type: Some("route".to_string()),
                        connector: Some(airway_name.to_string()),
                    });
                    prev = next;
                }
                true
            };

        let expand_procedure_from_entry =
            |kind: &str, procedure_name: &str, entry: &WasmPoint, segs: &mut Vec<RouteSegment>| -> Option<WasmPoint> {
                let pts = self.procedures.points(kind, procedure_name)?;
                let pts = &pts;
                if pts.len() < 2 {
                    return None;
                }
                let entry_name = entry.name.as_deref().unwrap_or("").to_uppercase();
                let start_idx = pts.iter().position(|p| p.code.to_uppercase() == entry_name)?;
                if start_idx >= pts.len() - 1 {
                    return None;
                }
                let mut prev = entry.clone();
                for pt in &pts[start_idx + 1..] {
                    let next = WasmPoint {
                        latitude: pt.latitude,
                        longitude: pt.longitude,
                        name: Some(pt.code.clone()),
                        kind: Some(pt.kind.clone()),
                    };
                    segs.push(RouteSegment {
                        start: prev,
                        end: next.clone(),
                        name: Some(procedure_name.to_string()),
                        segment_type: Some(kind.to_string()),
                        connector: Some(procedure_name.to_string()),
                    });
                    prev = next;
                }
                Some(prev)
            };

        for element in &elements {
            match element {
                Field15Element::Point(point) => {
                    let resolved = match point {
                        Point::Waypoint(name) | Point::Aerodrome(name) => resolve_code(name),
                        Point::Coordinates((lat, lon)) => Some(WasmPoint {
                            latitude: *lat,
                            longitude: *lon,
                            name: None,
                            kind: Some("coords".to_string()),
                        }),
                        Point::BearingDistance { point, .. } => match point.as_ref() {
                            Point::Waypoint(name) | Point::Aerodrome(name) => resolve_code(name),
                            Point::Coordinates((lat, lon)) => Some(WasmPoint {
                                latitude: *lat,
                                longitude: *lon,
                                name: None,
                                kind: Some("coords".to_string()),
                            }),
                            _ => None,
                        },
                    };
                    if let Some(exit) = resolved {
                        if let Some((airway_name, entry)) = pending_airway.take() {
                            // Try to expand the airway between entry and exit.
                            let expanded = expand_airway(&airway_name, &entry, &exit, &mut segments);
                            if !expanded {
                                // Fall back: single labelled segment entry → exit.
                                segments.push(RouteSegment {
                                    start: entry,
                                    end: exit.clone(),
                                    name: Some(airway_name.clone()),
                                    segment_type: Some("unresolved".to_string()),
                                    connector: Some(airway_name),
                                });
                            }
                        } else if let Some(prev) = last_point.take() {
                            let seg_name = current_connector.take();
                            let seg_type = current_segment_type.take();
                            let seg_connector = if seg_type.as_deref() == Some("dct") {
                                Some("DCT".to_string())
                            } else {
                                seg_name.clone()
                            };
                            segments.push(RouteSegment {
                                start: prev,
                                end: exit.clone(),
                                name: seg_name,
                                segment_type: seg_type,
                                connector: seg_connector,
                            });
                        } else {
                            current_connector = None;
                            current_segment_type = None;
                        }
                        last_point = Some(exit);
                    }
                }
                Field15Element::Connector(connector) => match connector {
                    Connector::Airway(name) => {
                        // Stash the airway name and current last_point as entry.
                        // We need the exit point (next Point token) to slice correctly.
                        if let Some(entry) = last_point.take() {
                            pending_airway = Some((name.clone(), entry));
                            current_segment_type = None;
                        } else {
                            // No entry point yet — treat as a labelled connector.
                            current_connector = Some(name.clone());
                            current_segment_type = Some("unresolved".to_string());
                        }
                    }
                    Connector::Direct => {
                        current_connector = None;
                        current_segment_type = Some("dct".to_string());
                    }
                    Connector::Sid(name) => {
                        if let Some(entry) = last_point.clone() {
                            if let Some(end) = expand_procedure_from_entry("SID", name, &entry, &mut segments) {
                                last_point = Some(end);
                                current_connector = None;
                                pending_airway = None;
                                current_segment_type = None;
                            } else {
                                current_connector = Some(name.clone());
                                current_segment_type = Some("unresolved".to_string());
                            }
                        } else {
                            current_connector = Some(name.clone());
                            current_segment_type = Some("unresolved".to_string());
                        }
                    }
                    Connector::Star(name) => {
                        if let Some(entry) = last_point.clone() {
                            if let Some(end) = expand_procedure_from_entry("STAR", name, &entry, &mut segments) {
                                last_point = Some(end);
                                current_connector = None;
                                pending_airway = None;
                                current_segment_type = None;
                            } else {
                                current_connector = Some(name.clone());
                                current_segment_type = Some("unresolved".to_string());
                            }
                        } else {
                            current_connector = Some(name.clone());
                            current_segment_type = Some("unresolved".to_string());
                        }
                    }
                    Connector::Nat(name) => {
                        current_connector = Some(name.clone());
                        current_segment_type = Some("NAT".to_string());
                    }
                    Connector::Pts(name) => {
                        current_connector = Some(name.clone());
                        current_segment_type = Some("PTS".to_string());
                    }
                    _ => {}
                },
                Field15Element::Modifier(_) => {}
            }
        }

        serde_wasm_bindgen::to_value(&segments).map_err(|e| JsValue::from_str(&e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::EurocontrolResolver;

    #[test]
    fn edition_airports_points_and_routes() {
        let edition = thrust::data::aiploader::Edition {
            manifest: serde_json::from_str(r#"{"format": 1, "country": "france", "effective": "2026-11-26"}"#).unwrap(),
            points: serde_json::from_str(
                r#"[{"id": "p1", "ident": "LFBO", "kind": "airport", "latitude": 43.63, "longitude": 1.37},
                    {"id": "p2", "ident": "TOU", "kind": "VOR/DME", "latitude": 43.68, "longitude": 1.31, "name": "TOULOUSE",
                     "frequency": "117.7 MHz", "channel": "124X"},
                    {"id": "p3", "ident": "FISTO", "kind": "waypoint", "latitude": 44.0, "longitude": 1.5}]"#,
            )
            .unwrap(),
            airports: serde_json::from_str(r#"[{"icao": "LFBO", "iata": "TLS", "latitude": 43.63, "longitude": 1.37}]"#)
                .unwrap(),
            routes: serde_json::from_str(r#"[{"designator": "UN871", "points": ["p2", "p3", "unknown"]}]"#).unwrap(),
            procedures: serde_json::from_str(
                r#"[{"airport": "LFBO", "kind": "SID", "designator": "FISTO5A",
                     "legs": [{"fix": "p1"}, {"fix": "p2"}, {"fix": "p2"}, {"fix": "p3"}]}]"#,
            )
            .unwrap(),
            airspaces: vec![],
        };
        let resolver =
            EurocontrolResolver::from_records(thrust::data::records::edition_records(&[&edition], "sia_france"))
                .unwrap();
        assert_eq!(resolver.airports.len(), 1);
        assert_eq!(resolver.airports[0].iata.as_deref(), Some("TLS"));
        let kinds: Vec<_> = resolver
            .navaids
            .iter()
            .map(|n| (n.code.as_str(), n.kind.as_str()))
            .collect();
        assert_eq!(kinds, [("TOU", "navaid"), ("FISTO", "fix")]);
        let tou = &resolver.navaids[0];
        assert_eq!(tou.r#type.as_deref(), Some("VOR/DME"));
        assert_eq!((tou.frequency, tou.channel.as_deref()), (Some(117.7), Some("124X")));
        assert_eq!(resolver.airways.len(), 1);
        let sids = resolver.procedures.resolve("SID", "FISTO5A", Some("LFBO"), None, None);
        assert_eq!(sids.len(), 1);
        let fixes: Vec<_> = sids[0].legs.iter().filter_map(|l| l.fix.as_deref()).collect();
        assert_eq!(fixes, ["LFBO", "TOU", "TOU", "FISTO"]);
        let points = resolver.procedures.points("SID", "FISTO5A").unwrap();
        assert_eq!(points.len(), 4);
    }

    #[test]
    fn xplane_files() {
        let data = thrust::data::xplane::XPlaneNavdata::from_texts(
            Some(" 44.29527778  001.74888889 NARAK\n99\n"),
            Some("3  43.68083333  001.30980556 000574 11770 130    0.0 TOU  TOULOUSE BLAGNAC VOR-DME\n"),
            Some("UN869 001 TOU 43.680833 1.309806\nUN869 002 NARAK 44.295278 1.748889\n"),
        );
        let resolver = EurocontrolResolver::from_records(data.records()).unwrap();
        let kinds: Vec<_> = resolver
            .navaids
            .iter()
            .map(|n| (n.code.as_str(), n.kind.as_str()))
            .collect();
        assert_eq!(kinds, [("NARAK", "fix"), ("TOU", "navaid")]);
        assert_eq!(resolver.navaids[1].frequency, Some(117.7));
        assert_eq!(resolver.airways.len(), 1);
    }

    #[test]
    fn cifp_and_xplane_procedures() {
        let text = "\
SUSAEAENRT   CHATY K20    R   L N34143269W118350015                       E0115     NAR           CHATY                    311752605
SUSAP KLAXK2ALAX     0     129YHN33563299W118242898E012000128         1800018000C    MNAR    LOS ANGELES INTL              360341906
SUSAP KLAXK2DCHATY52      010CHATYK2EA0EE      IF                                 + 05400     18000                        362771705
";
        let resolver = EurocontrolResolver::from_cifp(text).unwrap();
        let sids = resolver.procedures.resolve("SID", "CHATY5", Some("KLAX"), None, None);
        assert_eq!(sids.len(), 1);
        assert_eq!(sids[0].legs[0].altitude.as_ref().unwrap().to_string(), "≥ 5400 ft");
        assert_eq!(resolver.airports.len(), 1);

        let mut data = thrust::data::xplane::XPlaneNavdata::from_texts(
            Some(" 44.295277778    1.748888889  NARAK ENRT LF 2118994\n99\n"),
            None,
            None,
        );
        let sid = "SID:010,2,NARA1A,ALL,NARAK,LF,E,A,E   , ,   ,IF, , , , , ,      ,    ,    ,    ,    , ,     ,     ,     , ,   ,    ,   , , , , , , , , ;";
        data.add_cifp("LFBO", sid);
        let records = data.procedures("LFBO").unwrap();
        assert_eq!(records[0].legs[0].latitude, Some(44.295277778));
    }

    #[test]
    fn ddr_collapsed_sectors() {
        let mut files = std::collections::HashMap::new();
        files.insert("sectors.are".to_string(), ["3 P1", "0 0", "0 60", "60 60"].join("\n"));
        files.insert("sectors.sls".to_string(), ["LFBBN1 X P1 195 295"].join("\n"));
        files.insert(
            "sectors.spc".to_string(),
            ["A;LFBBCTA;BORDEAUX U/ACC;AUA;1;_", "S;LFBBN1;ES"].join("\n"),
        );
        let records = thrust::data::eurocontrol::ddr::records::DdrFiles::from_texts(files)
            .records()
            .unwrap();
        let resolver = EurocontrolResolver::from_records(records).unwrap();
        let cta = resolver.airspace("LFBBCTA").expect("LFBBCTA");
        assert_eq!(cta.name.as_deref(), Some("BORDEAUX U/ACC"));
        assert_eq!(cta.layers[0].upper, Some(295.0));
    }

    #[test]
    fn ddr_procedures() {
        let mut files = std::collections::HashMap::new();
        files.insert(
            "navpoints.nnpt".to_string(),
            ["KEPER;WPT;44.0;2.0;_", "NIMER;WPT;44.5;2.2;_"].join("\n"),
        );
        files.insert(
            "routes.routes".to_string(),
            [
                "L;KEPER9ELFBO;AP;999999999999;000000000000;KEPER;SP;1",
                "L;KEPER9ELFBO;AP;999999999999;000000000000;NIMER;SP;2",
            ]
            .join("\n"),
        );
        let records = thrust::data::eurocontrol::ddr::records::DdrFiles::from_texts(files)
            .records()
            .unwrap();
        let resolver = EurocontrolResolver::from_records(records).unwrap();
        assert!(resolver.airways.is_empty());
        let stars = resolver.procedures.resolve("STAR", "KEPER9E", None, Some("14R"), None);
        assert_eq!(stars.len(), 1);
        assert_eq!(stars[0].airport.as_deref(), Some("LFBO"));
        assert_eq!(stars[0].legs.len(), 2);
    }
}
