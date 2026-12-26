use wasm_bindgen::prelude::*;

use thrust::data::navaid;

use crate::models::NavpointRecord;

/// The VHF frequency (MHz) paired with a DME or TACAN channel (`82Y` →
/// 113.55), after the table of ICAO Annex 10; undefined for another text.
#[wasm_bindgen(js_name = channelFrequency)]
pub fn channel_frequency(channel: &str) -> Option<f64> {
    navaid::channel_frequency(channel)
}

/// The DME or TACAN channel paired with a VHF frequency in MHz (113.55 →
/// `82Y`); undefined for a frequency not in the table.
#[wasm_bindgen(js_name = frequencyChannel)]
pub fn frequency_channel(frequency: f64) -> Option<String> {
    navaid::frequency_channel(frequency)
}

/// A point (the best one, from an official source) completed with the
/// records of the same code within `withinKm` (1 km by default) of other
/// sources: the official source wins on the type, the status and the
/// channel (other official sources fill what it lacks); an open source
/// (`xplane`) only fills the frequency, when the point has neither
/// frequency nor channel, and never changes its type.
#[wasm_bindgen(js_name = completeNavpoint, unchecked_return_type = "NavpointRecord")]
pub fn complete_navpoint(
    #[wasm_bindgen(unchecked_param_type = "NavpointRecord")] candidate: JsValue,
    #[wasm_bindgen(unchecked_param_type = "NavpointRecord[]")] others: JsValue,
    within_km: Option<f64>,
) -> Result<JsValue, JsValue> {
    let error = |e: serde_wasm_bindgen::Error| JsValue::from_str(&e.to_string());
    let candidate: NavpointRecord = serde_wasm_bindgen::from_value(candidate).map_err(error)?;
    let others: Vec<NavpointRecord> = serde_wasm_bindgen::from_value(others).map_err(error)?;
    let others: Vec<navaid::NavpointRecord> = others.into_iter().map(Into::into).collect();
    let completed = navaid::completed(&candidate.into(), &others, within_km.unwrap_or(1.0));
    let serializer = serde_wasm_bindgen::Serializer::json_compatible();
    serde::Serialize::serialize(&NavpointRecord::from(completed), &serializer).map_err(error)
}
