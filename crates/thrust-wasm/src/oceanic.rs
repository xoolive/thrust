use wasm_bindgen::prelude::*;

use thrust::data::oceanic::{self, OceanicTrack};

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

/// Parse a Pacific track message: Oakland TDM or Fukuoka FLEX ROUTE blocks.
/// For Fukuoka messages, the validity is the one of the NOTAM (ISO 8601).
#[wasm_bindgen(js_name = parsePacots, unchecked_return_type = "OceanicTrack[]")]
pub fn parse_pacots(text: &str, valid_from: Option<String>, valid_to: Option<String>) -> Result<JsValue, JsValue> {
    to_js(&oceanic::parse_pacots(text, valid_from.as_deref(), valid_to.as_deref()))
}

/// Parse a response of the FAA NOTAM Management Service API (GeoJSON).
#[wasm_bindgen(js_name = parseNmsNotams, unchecked_return_type = "OceanicTrack[]")]
pub fn parse_nms_notams(json: &str) -> Result<JsValue, JsValue> {
    let tracks = oceanic::parse_nms_notams(json).map_err(|e| JsValue::from_str(&e.to_string()))?;
    to_js(&tracks)
}
