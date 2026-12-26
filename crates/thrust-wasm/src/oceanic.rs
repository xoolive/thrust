use std::collections::HashMap;

use wasm_bindgen::prelude::*;

use thrust::data::oceanic::{self, OceanicTrack};

use crate::models::NavpointRecord;

fn to_js(tracks: &[OceanicTrack]) -> Result<JsValue, JsValue> {
    let serializer = serde_wasm_bindgen::Serializer::json_compatible();
    serde::Serialize::serialize(tracks, &serializer).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Parse a North Atlantic track message (one or several parts). The year
/// dates the validity period, which is not in the message.
#[wasm_bindgen(js_name = parseNat, unchecked_return_type = "OceanicTrack[]")]
pub fn parse_nat(text: &str, year: i32) -> Result<JsValue, JsValue> {
    to_js(&oceanic::parse_nat(text, year))
}

/// Parse the public FAA feed of North Atlantic tracks
/// (https://nms.aim.faa.gov/datanat/nat.json).
#[wasm_bindgen(js_name = parseFaaNat, unchecked_return_type = "OceanicTrack[]")]
pub fn parse_faa_nat(json: &str) -> Result<JsValue, JsValue> {
    let tracks = oceanic::parse_faa_nat(json).map_err(|e| JsValue::from_str(&e.to_string()))?;
    to_js(&tracks)
}

/// Parse the text page of North Atlantic tracks of the FAA
/// (https://notams.aim.faa.gov/nat.html), the fallback of the JSON feed.
/// The year dates the validity periods.
#[wasm_bindgen(js_name = parseFaaNatText, unchecked_return_type = "OceanicTrack[]")]
pub fn parse_faa_nat_text(text: &str, year: i32) -> Result<JsValue, JsValue> {
    to_js(&oceanic::parse_faa_nat_text(text, year))
}

/// Places the named points of tracks with the navigation points of a
/// resolver (shared by `resolveTracks` of each resolver).
pub(crate) fn resolve_tracks(
    tracks: JsValue,
    index: &HashMap<String, Vec<usize>>,
    navaids: &[NavpointRecord],
) -> Result<JsValue, JsValue> {
    let mut tracks: Vec<OceanicTrack> =
        serde_wasm_bindgen::from_value(tracks).map_err(|e| JsValue::from_str(&e.to_string()))?;
    oceanic::resolve_points(&mut tracks, |name| {
        index
            .get(&name.to_uppercase())
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&i| navaids.get(i))
                    .map(|n| (n.latitude, n.longitude))
                    .collect()
            })
            .unwrap_or_default()
    });
    to_js(&tracks)
}
