use pyo3::{exceptions::PyOSError, prelude::*, types::PyDict};
use serde_json::Value;
use std::path::PathBuf;
use thrust::data::aiploader::Edition;
use thrust::data::core::aixm51::dataset::parse_aixm_dataset;
use thrust::data::eurocontrol::ddr::airports::parse_airports_path;
use thrust::data::faa::nasr::parse_field15_data_from_nasr_zip;

#[pyclass(get_all)]
#[derive(Debug, Clone)]
pub struct AirportRecord {
    code: String,
    latitude: f64,
    longitude: f64,
    altitude: Option<f64>,
    iata: Option<String>,
    icao: Option<String>,
    name: Option<String>,
    /// `airport`, `heliport`, `airport_heliport`, `landing_site` (AIXM), or
    /// `seaplane_base`, `gliderport`, `ultralight`, `balloonport` (FAA
    /// ArcGIS), or `other` (EUROCONTROL location indicators outside its
    /// area, such as cities), when the source says it
    kind: Option<String>,
    country: Option<String>,
    source: String,
}

impl From<thrust::data::records::AirportRecord> for AirportRecord {
    fn from(airport: thrust::data::records::AirportRecord) -> Self {
        AirportRecord {
            code: airport.code,
            latitude: airport.latitude,
            longitude: airport.longitude,
            altitude: None,
            iata: airport.iata,
            icao: airport.icao,
            name: airport.name,
            kind: airport.kind,
            country: airport.region,
            source: airport.source,
        }
    }
}

#[pymethods]
impl AirportRecord {
    fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let d = PyDict::new(py);
        d.set_item("code", &self.code)?;
        d.set_item("latitude", self.latitude)?;
        d.set_item("longitude", self.longitude)?;
        d.set_item("source", &self.source)?;
        if let Some(altitude) = self.altitude {
            d.set_item("altitude", altitude)?;
        }
        if let Some(kind) = &self.kind {
            d.set_item("kind", kind)?;
        }
        if let Some(iata) = &self.iata {
            d.set_item("iata", iata)?;
        }
        if let Some(icao) = &self.icao {
            d.set_item("icao", icao)?;
        }
        if let Some(name) = &self.name {
            d.set_item("name", name)?;
        }
        if let Some(country) = &self.country {
            d.set_item("country", country)?;
        }
        Ok(d.into())
    }
}

#[pyclass]
pub struct AixmAirportsSource {
    airports: Vec<AirportRecord>,
}

#[pymethods]
impl AixmAirportsSource {
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let source = crate::aixm::open_source(&path, when)?;
        let airports = parse_aixm_dataset(source.as_ref())
            .map_err(|e| PyOSError::new_err(e.to_string()))?
            .airports
            .into_iter()
            .map(|airport| AirportRecord {
                code: airport.code,
                latitude: airport.latitude,
                longitude: airport.longitude,
                altitude: None,
                iata: airport.iata,
                icao: airport.icao,
                name: airport.name,
                kind: airport.kind,
                country: None,
                source: airport.source,
            })
            .collect();

        Ok(Self { airports })
    }

    fn resolve_airport(&self, code: String) -> Vec<AirportRecord> {
        let upper = code.to_uppercase();
        self.airports
            .iter()
            .filter(|record| record.code == upper)
            .cloned()
            .collect()
    }

    fn list_airports(&self) -> Vec<AirportRecord> {
        self.airports.clone()
    }
}

#[pyclass]
pub struct NasrAirportsSource {
    airports: Vec<AirportRecord>,
}

#[pymethods]
impl NasrAirportsSource {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let data = parse_field15_data_from_nasr_zip(path).map_err(|e| PyOSError::new_err(e.to_string()))?;

        let airports = data
            .points
            .into_iter()
            .filter(|point| point.kind == "AIRPORT")
            .map(|point| AirportRecord {
                code: point.identifier.clone().to_uppercase(),
                latitude: point.latitude,
                longitude: point.longitude,
                altitude: None,
                // one record per code: the FAA code (LAX), often the IATA
                // code, and the ICAO code (KLAX)
                iata: Some(point.identifier.to_uppercase()).filter(|c| c.len() == 3),
                icao: Some(point.identifier.to_uppercase()).filter(|c| c.len() == 4),
                name: point.name,
                kind: None,
                country: None,
                source: "faa_nasr".to_string(),
            })
            .collect();

        Ok(Self { airports })
    }

    fn resolve_airport(&self, code: String) -> Vec<AirportRecord> {
        let upper = code.to_uppercase();
        self.airports
            .iter()
            .filter(|record| record.code == upper)
            .cloned()
            .collect()
    }

    fn list_airports(&self) -> Vec<AirportRecord> {
        self.airports.clone()
    }
}

/// The airports of editions of aiploader (or of an export of the SIA): the
/// first one of each ICAO code.
fn edition_airports(editions: &[&Edition], source: &str) -> Vec<AirportRecord> {
    thrust::data::records::edition_records(editions, source)
        .airports
        .into_iter()
        .map(|airport| AirportRecord {
            code: airport.code,
            latitude: airport.latitude,
            longitude: airport.longitude,
            altitude: None,
            iata: airport.iata,
            icao: airport.icao,
            name: airport.name,
            kind: airport.kind,
            country: airport.region,
            source: airport.source,
        })
        .collect()
}

fn resolve_in(airports: &[AirportRecord], code: &str) -> Vec<AirportRecord> {
    let upper = code.to_uppercase();
    airports
        .iter()
        .filter(|record| record.code == upper || record.iata.as_deref() == Some(upper.as_str()))
        .cloned()
        .collect()
}

/// The airports of the archives of aiploader in a folder
/// (`<root>/<region>/<country>/<date>.tar.zst`), in effect at `when` (a datetime, a
/// date or a string; now if None).
#[pyclass]
pub struct AiploaderAirportsSource {
    airports: Vec<AirportRecord>,
}

#[pymethods]
impl AiploaderAirportsSource {
    #[new]
    #[pyo3(signature = (root, when=None, country=None))]
    fn new(root: PathBuf, when: Option<&Bound<'_, PyAny>>, country: Option<String>) -> PyResult<Self> {
        let when = crate::airac::when_arg(when)?;
        let editions = thrust::data::aiploader::at_country(&root, when, country.as_deref())
            .map_err(|e| PyOSError::new_err(e.to_string()))?;
        let editions: Vec<&Edition> = editions.iter().collect();
        Ok(Self {
            airports: edition_airports(&editions, "aiploader"),
        })
    }

    fn resolve_airport(&self, code: String) -> Vec<AirportRecord> {
        resolve_in(&self.airports, &code)
    }

    fn list_airports(&self) -> Vec<AirportRecord> {
        self.airports.clone()
    }
}

/// The aerodromes of an export of the SIA (France): `path` is the zip file,
/// or a folder of exports (the one in effect at `when`, the latest one if
/// None).
#[pyclass]
pub struct SiaFranceAirportsSource {
    airports: Vec<AirportRecord>,
}

#[pymethods]
impl SiaFranceAirportsSource {
    #[new]
    #[pyo3(signature = (path, when=None))]
    fn new(path: PathBuf, when: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let edition = crate::aixm::sia_france_edition(&path, crate::airac::when_arg(when)?)?;
        Ok(Self {
            airports: edition_airports(&[&edition], thrust::data::sia_france::LABEL),
        })
    }

    fn resolve_airport(&self, code: String) -> Vec<AirportRecord> {
        resolve_in(&self.airports, &code)
    }

    fn list_airports(&self) -> Vec<AirportRecord> {
        self.airports.clone()
    }
}

fn value_to_f64(v: Option<&Value>) -> Option<f64> {
    v.and_then(|x| x.as_f64().or_else(|| x.as_i64().map(|n| n as f64)))
}

fn value_to_string(v: Option<&Value>) -> Option<String> {
    v.and_then(|x| x.as_str().map(|s| s.to_string()))
}

fn parse_coord(value: &Value) -> Option<f64> {
    if let Some(v) = value.as_f64() {
        return Some(v);
    }
    let s = value.as_str()?.trim();
    // FAA ArcGIS airport strings look like 51-53-00.8980N
    let hemi = s.chars().last()?;
    let sign = match hemi {
        'N' | 'E' => 1.0,
        'S' | 'W' => -1.0,
        _ => 1.0,
    };
    let core = s.strip_suffix(hemi).unwrap_or(s);
    let parts: Vec<&str> = core.split('-').collect();
    if parts.len() != 3 {
        return core.parse::<f64>().ok();
    }
    let deg = parts[0].parse::<f64>().ok()?;
    let min = parts[1].parse::<f64>().ok()?;
    let sec = parts[2].parse::<f64>().ok()?;
    Some(sign * (deg + min / 60.0 + sec / 3600.0))
}

#[pyclass]
pub struct DdrAirportsSource {
    airports: Vec<AirportRecord>,
}

#[pymethods]
impl DdrAirportsSource {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        let parsed = parse_airports_path(path).map_err(|e| PyOSError::new_err(e.to_string()))?;
        let airports = parsed
            .into_iter()
            .map(|airport| AirportRecord {
                code: airport.code.clone(),
                latitude: airport.latitude,
                longitude: airport.longitude,
                altitude: None,
                iata: None,
                icao: Some(airport.code),
                name: None,
                kind: None,
                country: None,
                source: "eurocontrol_ddr".to_string(),
            })
            .collect();

        Ok(Self { airports })
    }

    fn resolve_airport(&self, code: String) -> Vec<AirportRecord> {
        let upper = code.to_uppercase();
        self.airports
            .iter()
            .filter(|record| record.code == upper)
            .cloned()
            .collect()
    }

    fn list_airports(&self) -> Vec<AirportRecord> {
        self.airports.clone()
    }
}

#[pyclass]
pub struct FaaArcgisAirportsSource {
    airports: Vec<AirportRecord>,
}

#[pymethods]
impl FaaArcgisAirportsSource {
    #[new]
    fn new(path: PathBuf) -> PyResult<Self> {
        // faa_airports.json, or compressed with Zstandard (.json.zst)
        let payload: Value = thrust::data::faa::arcgis::read_faa_arcgis_file(&path, "faa_airports.json")
            .map_err(|e| PyOSError::new_err(e.to_string()))?
            .ok_or_else(|| PyOSError::new_err(format!("no faa_airports.json(.zst) in {}", path.display())))?;

        let mut airports = Vec::new();
        for feat in payload
            .get("features")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default()
        {
            let props = feat.get("properties").unwrap_or(&Value::Null);
            let ident = value_to_string(props.get("IDENT")).unwrap_or_default().to_uppercase();
            let icao = value_to_string(props.get("ICAO_ID")).map(|x| x.to_uppercase());
            if ident.is_empty() && icao.is_none() {
                continue;
            }

            let latitude = props.get("LATITUDE").and_then(parse_coord);
            let longitude = props.get("LONGITUDE").and_then(parse_coord);
            let (latitude, longitude) = match (latitude, longitude) {
                (Some(lat), Some(lon)) => (lat, lon),
                _ => continue,
            };

            let code = if ident.is_empty() {
                icao.clone().unwrap_or_default()
            } else {
                ident.clone()
            };
            if code.is_empty() {
                continue;
            }

            airports.push(AirportRecord {
                code,
                latitude,
                longitude,
                altitude: value_to_f64(props.get("ELEVATION")),
                iata: if ident.len() == 3 { Some(ident) } else { None },
                icao,
                name: value_to_string(props.get("NAME")),
                kind: None,
                country: None,
                source: "faa_arcgis".to_string(),
            });
        }

        Ok(Self { airports })
    }

    fn resolve_airport(&self, code: String) -> Vec<AirportRecord> {
        let upper = code.to_uppercase();
        self.airports
            .iter()
            .filter(|record| record.code == upper)
            .cloned()
            .collect()
    }

    fn list_airports(&self) -> Vec<AirportRecord> {
        self.airports.clone()
    }
}

pub fn init(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let m = PyModule::new(py, "airports")?;
    m.add_class::<AirportRecord>()?;
    m.add_class::<AixmAirportsSource>()?;
    m.add_class::<NasrAirportsSource>()?;
    m.add_class::<DdrAirportsSource>()?;
    m.add_class::<FaaArcgisAirportsSource>()?;
    m.add_class::<AiploaderAirportsSource>()?;
    m.add_class::<SiaFranceAirportsSource>()?;
    Ok(m)
}
