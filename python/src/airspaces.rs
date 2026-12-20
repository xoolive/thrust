use pyo3::{exceptions::PyOSError, prelude::*, types::PyDict};
use serde_json::Value;
use std::path::PathBuf;
use thrust::data::core::aixm::airspace::{parse_airspaces, Airspace, AirspaceVolume};
use thrust::data::eurocontrol::ddr::airspaces::{parse_fra_layers_path, parse_sector_layers_path, DdrSectorLayer};
use thrust::data::faa::arcgis::{
    parse_faa_airspace_boundary, parse_faa_class_airspace, parse_faa_prohibited_airspace, parse_faa_route_airspace,
    parse_faa_special_use_airspace, FaaFeature,
};
use thrust::data::faa::nasr::parse_airspaces_from_nasr_bytes;

#[pyclass(get_all)]
#[derive(Debug, Clone)]
pub struct AirspaceRecord {
    designator: String,
    name: Option<String>,
    type_: Option<String>,
    lower: Option<f64>,
    upper: Option<f64>,
    coordinates: Vec<(f64, f64)>,
    source: String,
}

#[pymethods]
impl AirspaceRecord {
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("designator", &self.designator)?;
        d.set_item("source", &self.source)?;
        d.set_item("coordinates", &self.coordinates)?;
        if let Some(name) = &self.name {
            d.set_item("name", name)?;
        }
        if let Some(type_) = &self.type_ {
            d.set_item("type", type_)?;
        }
        if let Some(lower) = self.lower {
            d.set_item("lower", lower)?;
        }
        if let Some(upper) = self.upper {
            d.set_item("upper", upper)?;
        }
        Ok(d.into())
    }
}

type Volume = (Vec<(f64, f64)>, Option<f64>, Option<f64>);

/// The volumes of an airspace with a boundary, its own or those of the
/// airspaces it refers to (with the limits of the referring volume when it
/// has some, as for a horizontal projection), in flight levels.
fn compose_volumes(id: &str, parsed: &std::collections::HashMap<String, Airspace>, depth: usize) -> Vec<Volume> {
    let Some(airspace) = parsed.get(id) else {
        return vec![];
    };
    if depth > 8 {
        return vec![];
    }
    let mut volumes = vec![];
    for volume in &airspace.volumes {
        let lower = AirspaceVolume::flight_level(volume.lower_limit.as_deref(), volume.lower_limit_uom.as_deref());
        let upper = AirspaceVolume::flight_level(volume.upper_limit.as_deref(), volume.upper_limit_uom.as_deref());
        if volume.polygon.len() >= 3 {
            volumes.push((volume.polygon.clone(), lower, upper));
        } else if let Some(component) = &volume.component_airspace {
            let own = volume.lower_limit.is_some() || volume.upper_limit.is_some();
            for (polygon, l, u) in compose_volumes(component, parsed, depth + 1) {
                volumes.push(if own { (polygon, lower, upper) } else { (polygon, l, u) });
            }
        }
    }
    volumes
}

#[pyclass]
pub struct AixmAirspacesSource {
    airspaces: Vec<AirspaceRecord>,
}

#[pymethods]
impl AixmAirspacesSource {
    /// The airspaces of AIXM data (see `AixmAirportsSource`), with limits
    /// in flight levels.
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<chrono::DateTime<chrono::Utc>>) -> PyResult<Self> {
        let source = crate::aixm::open_source(&path, when)?;
        let parsed = parse_airspaces(source.as_ref()).map_err(|e| PyOSError::new_err(e.to_string()))?;

        // the airspaces of EUROCONTROL (LFBBCTA, LFBB) are made of others
        // (their volumes refer to the parts they are made of, with their
        // own limits or those of the parts): the volumes with a boundary,
        // found through these references
        let mut airspaces = Vec::new();
        for (id, airspace) in &parsed {
            let Some(designator) = airspace.designator.clone() else {
                continue; // the parts, only seen through the others
            };
            for (polygon, lower, upper) in compose_volumes(id, &parsed, 0) {
                airspaces.push(AirspaceRecord {
                    designator: designator.clone(),
                    name: airspace.name.clone(),
                    type_: airspace.type_.clone(),
                    lower,
                    upper,
                    coordinates: polygon.iter().map(|(lat, lon)| (*lon, *lat)).collect(),
                    source: source.label().to_string(),
                });
            }
        }

        Ok(Self { airspaces })
    }

    fn list_airspaces(&self) -> Vec<AirspaceRecord> {
        self.airspaces.clone()
    }

    fn resolve_airspace(&self, designator: String) -> Vec<AirspaceRecord> {
        let key = designator.to_uppercase();
        self.airspaces
            .iter()
            .filter(|a| a.designator.to_uppercase() == key)
            .cloned()
            .collect()
    }
}

#[pyclass]
pub struct DdrAirspacesSource {
    airspaces: Vec<AirspaceRecord>,
}

#[pyclass]
pub struct AixmFraAirspacesSource {
    airspaces: Vec<AirspaceRecord>,
}

#[pymethods]
impl AixmFraAirspacesSource {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let base = AixmAirspacesSource::new(path, None)?;
        let airspaces = base
            .airspaces
            .into_iter()
            .filter(|a| {
                let d = a.designator.to_uppercase();
                let n = a.name.clone().unwrap_or_default().to_uppercase();
                let t = a.type_.clone().unwrap_or_default().to_uppercase();
                d.contains("FRA") || n.contains("FRA") || t.contains("FRA")
            })
            .collect();
        Ok(Self { airspaces })
    }

    fn list_airspaces(&self) -> Vec<AirspaceRecord> {
        self.airspaces.clone()
    }

    fn resolve_airspace(&self, designator: String) -> Vec<AirspaceRecord> {
        let key = designator.to_uppercase();
        self.airspaces
            .iter()
            .filter(|a| a.designator.to_uppercase() == key)
            .cloned()
            .collect()
    }
}

#[pyclass]
pub struct DdrFraAirspacesSource {
    airspaces: Vec<AirspaceRecord>,
}

#[pymethods]
impl DdrFraAirspacesSource {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let layers = parse_fra_layers_path(path).map_err(|e| PyOSError::new_err(e.to_string()))?;

        let airspaces = layers
            .into_iter()
            .map(|layer: DdrSectorLayer| AirspaceRecord {
                designator: layer.designator,
                name: None,
                type_: Some("FRA".to_string()),
                lower: Some(layer.lower),
                upper: Some(layer.upper),
                coordinates: layer.coordinates,
                source: "eurocontrol_ddr".to_string(),
            })
            .collect();

        Ok(Self { airspaces })
    }

    fn list_airspaces(&self) -> Vec<AirspaceRecord> {
        self.airspaces.clone()
    }

    fn resolve_airspace(&self, designator: String) -> Vec<AirspaceRecord> {
        let key = designator.to_uppercase();
        self.airspaces
            .iter()
            .filter(|a| a.designator.to_uppercase() == key)
            .cloned()
            .collect()
    }
}

#[pymethods]
impl DdrAirspacesSource {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let layers = parse_sector_layers_path(path).map_err(|e| PyOSError::new_err(e.to_string()))?;

        let airspaces = layers
            .into_iter()
            .map(|layer: DdrSectorLayer| AirspaceRecord {
                designator: layer.designator,
                name: None,
                type_: None,
                lower: Some(layer.lower),
                upper: Some(layer.upper),
                coordinates: layer.coordinates,
                source: "eurocontrol_ddr".to_string(),
            })
            .collect();

        Ok(Self { airspaces })
    }

    fn list_airspaces(&self) -> Vec<AirspaceRecord> {
        self.airspaces.clone()
    }

    fn resolve_airspace(&self, designator: String) -> Vec<AirspaceRecord> {
        let key = designator.to_uppercase();
        self.airspaces
            .iter()
            .filter(|a| a.designator.to_uppercase() == key)
            .cloned()
            .collect()
    }
}

fn value_to_f64(v: Option<&Value>) -> Option<f64> {
    v.and_then(|x| x.as_f64().or_else(|| x.as_i64().map(|n| n as f64)))
}

fn value_to_string(v: Option<&Value>) -> Option<String> {
    v.and_then(|x| x.as_str().map(|s| s.to_string()))
}

fn geometry_to_polygons(geometry: &Value) -> Vec<Vec<(f64, f64)>> {
    let gtype = geometry.get("type").and_then(|v| v.as_str());
    let coords = geometry.get("coordinates");

    match (gtype, coords) {
        (Some("Polygon"), Some(c)) => c
            .as_array()
            .and_then(|rings| rings.first().cloned())
            .and_then(|ring| ring.as_array().cloned())
            .map(|ring| {
                ring.into_iter()
                    .filter_map(|pt| {
                        let arr = pt.as_array()?;
                        if arr.len() < 2 {
                            return None;
                        }
                        let lon = arr[0].as_f64()?;
                        let lat = arr[1].as_f64()?;
                        Some((lon, lat))
                    })
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .collect(),
        (Some("MultiPolygon"), Some(c)) => c
            .as_array()
            .map(|polys| {
                polys
                    .iter()
                    .filter_map(|poly| {
                        let ring = poly.as_array()?.first()?.as_array()?;
                        Some(
                            ring.iter()
                                .filter_map(|pt| {
                                    let arr = pt.as_array()?;
                                    if arr.len() < 2 {
                                        return None;
                                    }
                                    let lon = arr[0].as_f64()?;
                                    let lat = arr[1].as_f64()?;
                                    Some((lon, lat))
                                })
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
        _ => vec![],
    }
}

fn features_to_airspaces(features: Vec<FaaFeature>) -> Vec<AirspaceRecord> {
    let mut out = Vec::new();
    for feature in features {
        let properties = feature.properties;
        let polygons = geometry_to_polygons(&feature.geometry);
        if polygons.is_empty() {
            continue;
        }

        let designator = value_to_string(properties.get("IDENT"))
            .or_else(|| value_to_string(properties.get("NAME")))
            .unwrap_or_else(|| "UNKNOWN".to_string());
        let name = value_to_string(properties.get("NAME"));
        let type_ = value_to_string(properties.get("TYPE_CODE"));
        let lower =
            value_to_f64(properties.get("LOWER_VAL")).map(|v| if (v + 9998.0).abs() < f64::EPSILON { 0.0 } else { v });
        let upper = value_to_f64(properties.get("UPPER_VAL")).map(|v| {
            if (v + 9998.0).abs() < f64::EPSILON {
                f64::INFINITY
            } else {
                v
            }
        });

        for polygon in polygons {
            if polygon.len() < 3 {
                continue;
            }
            out.push(AirspaceRecord {
                designator: designator.clone(),
                name: name.clone(),
                type_: type_.clone(),
                lower,
                upper,
                coordinates: polygon,
                source: "faa_arcgis".to_string(),
            });
        }
    }
    out
}

#[pyclass]
pub struct FaaAirspacesSource {
    airspaces: Vec<AirspaceRecord>,
}

#[pyclass]
pub struct NasrAirspacesSource {
    airspaces: Vec<AirspaceRecord>,
}

#[pymethods]
impl NasrAirspacesSource {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let bytes = std::fs::read(path).map_err(|e| PyOSError::new_err(e.to_string()))?;
        let parsed = parse_airspaces_from_nasr_bytes(&bytes).map_err(|e| PyOSError::new_err(e.to_string()))?;

        let airspaces = parsed
            .into_iter()
            .filter(|a| a.coordinates.len() >= 3)
            .map(|a| AirspaceRecord {
                designator: a.designator,
                name: a.name,
                type_: a.type_,
                lower: a.lower,
                upper: a.upper,
                coordinates: a.coordinates,
                source: "faa_nasr".to_string(),
            })
            .collect();

        Ok(Self { airspaces })
    }

    fn list_airspaces(&self) -> Vec<AirspaceRecord> {
        self.airspaces.clone()
    }

    fn resolve_airspace(&self, designator: String) -> Vec<AirspaceRecord> {
        let key = designator.to_uppercase();
        self.airspaces
            .iter()
            .filter(|a| a.designator.to_uppercase() == key)
            .cloned()
            .collect()
    }
}

#[pymethods]
impl FaaAirspacesSource {
    #[new]
    #[pyo3(signature = (path=None))]
    fn new(path: Option<PathBuf>) -> PyResult<Self> {
        let features: Vec<FaaFeature> = if let Some(root) = path {
            let names = [
                "faa_airspace_boundary.json",
                "faa_class_airspace.json",
                "faa_special_use_airspace.json",
                "faa_route_airspace.json",
                "faa_prohibited_airspace.json",
            ];

            let mut all = Vec::new();
            for filename in names {
                let path = root.join(filename);
                if !path.exists() {
                    continue;
                }
                let file = std::fs::File::open(path).map_err(|e| PyOSError::new_err(e.to_string()))?;
                let payload: Value = serde_json::from_reader(file).map_err(|e| PyOSError::new_err(e.to_string()))?;
                let features = payload
                    .get("features")
                    .and_then(|x| x.as_array())
                    .map(|arr| {
                        arr.iter()
                            .map(|feature| FaaFeature {
                                properties: feature.get("properties").cloned().unwrap_or(Value::Null),
                                geometry: feature.get("geometry").cloned().unwrap_or(Value::Null),
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                all.extend(features);
            }
            all
        } else {
            let mut all = Vec::new();
            all.extend(parse_faa_airspace_boundary().map_err(|e| PyOSError::new_err(e.to_string()))?);
            all.extend(parse_faa_class_airspace().map_err(|e| PyOSError::new_err(e.to_string()))?);
            all.extend(parse_faa_special_use_airspace().map_err(|e| PyOSError::new_err(e.to_string()))?);
            all.extend(parse_faa_route_airspace().map_err(|e| PyOSError::new_err(e.to_string()))?);
            all.extend(parse_faa_prohibited_airspace().map_err(|e| PyOSError::new_err(e.to_string()))?);
            all
        };

        let airspaces = features_to_airspaces(features);
        Ok(Self { airspaces })
    }

    fn list_airspaces(&self) -> Vec<AirspaceRecord> {
        self.airspaces.clone()
    }

    fn resolve_airspace(&self, designator: String) -> Vec<AirspaceRecord> {
        let key = designator.to_uppercase();
        self.airspaces
            .iter()
            .filter(|a| a.designator.to_uppercase() == key)
            .cloned()
            .collect()
    }
}

pub fn init(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let m = PyModule::new(py, "airspaces")?;
    m.add_class::<AirspaceRecord>()?;
    m.add_class::<AixmAirspacesSource>()?;
    m.add_class::<AixmFraAirspacesSource>()?;
    m.add_class::<DdrAirspacesSource>()?;
    m.add_class::<DdrFraAirspacesSource>()?;
    m.add_class::<FaaAirspacesSource>()?;
    m.add_class::<NasrAirspacesSource>()?;
    Ok(m)
}
