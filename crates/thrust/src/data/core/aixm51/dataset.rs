use std::collections::HashMap;

use quick_xml::name::QName;
use serde::{Deserialize, Serialize};

use crate::error::ThrustError;

use super::geometry::{href, parse_positions};
use super::{find_node, read_text, xml_reader, AixmSource};

/// The feature types needed to build a data set.
pub const AIXM_REQUIRED_FEATURES: [&str; 5] = ["AirportHeliport", "Navaid", "DesignatedPoint", "Route", "RouteSegment"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AirportRecord {
    pub code: String,
    pub iata: Option<String>,
    pub icao: Option<String>,
    pub name: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    pub region: Option<String>,
    pub source: String,
    /// What it is, when the source says: `airport`, `heliport` (AIXM `HP`),
    /// `airport_heliport` (`AH`, both), `landing_site` (`LS`) or `other`
    /// (`OTHER`: the location indicators of EUROCONTROL outside its area,
    /// cities among them: ZBBB BEIJING CITY, ZGCS CHANGSHA/DATUOPU).
    #[serde(default)]
    pub kind: Option<String>,
}

/// The kind of an AIXM `AirportHeliport` (`codeAirportHeliport`): `AD`
/// airport, `HP` heliport, `AH` both, `LS` landing site, `OTHER` other.
pub fn airport_kind(code: &str) -> Option<String> {
    match code.trim() {
        "AD" => Some("airport"),
        "HP" => Some("heliport"),
        "AH" => Some("airport_heliport"),
        "LS" => Some("landing_site"),
        "OTHER" => Some("other"),
        _ => None,
    }
    .map(str::to_string)
}

pub use crate::data::navaid::NavpointRecord;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AirwayPointRecord {
    pub code: String,
    pub raw_code: String,
    pub kind: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AirwayRecord {
    pub name: String,
    pub source: String,
    pub route_class: Option<String>,
    pub points: Vec<AirwayPointRecord>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AixmDataset {
    pub airports: Vec<AirportRecord>,
    pub navaids: Vec<NavpointRecord>,
    pub airways: Vec<AirwayRecord>,
}

type PointRefIndex = HashMap<String, AirwayPointRecord>;
type NavpointsWithRefIndex = (Vec<NavpointRecord>, PointRefIndex);

/// The airports, navigation points and airways of an AIXM source.
pub fn parse_aixm_dataset(source: &dyn AixmSource) -> Result<AixmDataset, ThrustError> {
    for feature in AIXM_REQUIRED_FEATURES {
        if !source.has(feature) {
            return Err(ThrustError::MissingField(format!("missing AIXM features '{feature}'")));
        }
    }
    // the airports, the designated points and the navaids side by side
    #[cfg(not(target_arch = "wasm32"))]
    let (airports, points, navaids) = std::thread::scope(|scope| {
        let airports = scope.spawn(|| parse_aixm_airports(source));
        let navaids = scope.spawn(|| parse_aixm_navaids(source));
        let points = parse_aixm_designated_points(source);
        (
            airports.join().expect("airports thread"),
            points,
            navaids.join().expect("navaids thread"),
        )
    });
    #[cfg(target_arch = "wasm32")]
    let (airports, points, navaids) = (
        parse_aixm_airports(source),
        parse_aixm_designated_points(source),
        parse_aixm_navaids(source),
    );
    let airports = airports?;
    let (designated_points, designated_points_by_id) = points?;
    let (mut navaids, navaids_by_id) = navaids?;

    navaids.extend(designated_points);
    let mut point_refs = designated_points_by_id;
    point_refs.extend(navaids_by_id);

    let airways = parse_aixm_airways(source, &point_refs)?;

    Ok(AixmDataset {
        airports,
        navaids,
        airways,
    })
}

fn parse_aixm_airports(source: &dyn AixmSource) -> Result<Vec<AirportRecord>, ThrustError> {
    let mut out = Vec::new();
    source.read("AirportHeliport", &mut |document| {
        let mut reader = xml_reader(document);
        while find_node(&mut reader, vec![QName("aixm:AirportHeliport")], None).is_ok() {
            let mut icao = String::new();
            let mut iata = None;
            let mut name = String::new();
            let mut latitude = 0.0_f64;
            let mut longitude = 0.0_f64;
            let mut kind = None;
            while let Ok(node) = find_node(
                &mut reader,
                vec![
                    QName("aixm:locationIndicatorICAO"),
                    QName("aixm:designatorIATA"),
                    QName("aixm:name"),
                    QName("aixm:type"),
                    QName("aixm:ElevatedPoint"),
                ],
                Some(QName("aixm:AirportHeliport")),
            ) {
                match node.name {
                    QName("aixm:locationIndicatorICAO") => icao = read_text(&mut reader, node.name)?,
                    QName("aixm:designatorIATA") => iata = Some(read_text(&mut reader, node.name)?),
                    // the airport's name, not the one of the city it serves
                    // after it (DAAG: ALGER / HOUARI BOUMEDIENE, then ALGER)
                    QName("aixm:name") => {
                        let text = read_text(&mut reader, node.name)?;
                        if name.is_empty() {
                            name = text;
                        }
                    }
                    QName("aixm:type") => kind = airport_kind(&read_text(&mut reader, node.name)?),
                    QName("aixm:ElevatedPoint") => {
                        while let Ok(pos) =
                            find_node(&mut reader, vec![QName("gml:pos")], Some(QName("aixm:ElevatedPoint")))
                        {
                            let coords: Vec<f64> = read_text(&mut reader, pos.name)?
                                .split_whitespace()
                                .filter_map(|s| s.parse::<f64>().ok())
                                .collect();
                            if coords.len() == 2 {
                                latitude = coords[0];
                                longitude = coords[1];
                            }
                        }
                    }
                    _ => {}
                }
            }

            if !icao.is_empty() {
                let name_value = if name.is_empty() { None } else { Some(name.clone()) };
                out.push(AirportRecord {
                    code: icao.to_uppercase(),
                    iata: iata.clone().map(|v| v.to_uppercase()),
                    icao: Some(icao.to_uppercase()),
                    name: name_value.clone(),
                    latitude,
                    longitude,
                    region: None,
                    source: source.label().to_string(),
                    kind: kind.clone(),
                });
                if let Some(iata_code) = iata {
                    out.push(AirportRecord {
                        code: iata_code.to_uppercase(),
                        iata: Some(iata_code.to_uppercase()),
                        icao: Some(icao.to_uppercase()),
                        name: name_value,
                        latitude,
                        longitude,
                        region: None,
                        source: source.label().to_string(),
                        kind: kind.clone(),
                    });
                }
            }
        }
        Ok(())
    })?;
    Ok(out)
}

fn parse_aixm_designated_points(source: &dyn AixmSource) -> Result<NavpointsWithRefIndex, ThrustError> {
    let mut out = Vec::new();
    let mut by_id: HashMap<String, AirwayPointRecord> = HashMap::new();
    source.read("DesignatedPoint", &mut |document| {
        let mut reader = xml_reader(document);
        while find_node(&mut reader, vec![QName("aixm:DesignatedPoint")], None).is_ok() {
            let mut identifier = String::new();
            let mut designator = String::new();
            let mut name = None;
            let mut latitude = 0.0_f64;
            let mut longitude = 0.0_f64;
            let mut point_type = None;
            while let Ok(node) = find_node(
                &mut reader,
                vec![
                    QName("gml:identifier"),
                    QName("aixm:name"),
                    QName("aixm:designator"),
                    QName("aixm:type"),
                    QName("aixm:Point"),
                ],
                Some(QName("aixm:DesignatedPoint")),
            ) {
                match node.name {
                    QName("gml:identifier") => identifier = read_text(&mut reader, node.name)?,
                    QName("aixm:name") => name = Some(read_text(&mut reader, node.name)?),
                    QName("aixm:designator") => designator = read_text(&mut reader, node.name)?,
                    QName("aixm:type") => point_type = Some(read_text(&mut reader, node.name)?),
                    QName("aixm:Point") => {
                        while let Ok(pos) = find_node(&mut reader, vec![QName("gml:pos")], Some(node.name)) {
                            let coords: Vec<f64> = read_text(&mut reader, pos.name)?
                                .split_whitespace()
                                .filter_map(|s| s.parse::<f64>().ok())
                                .collect();
                            if coords.len() == 2 {
                                latitude = coords[0];
                                longitude = coords[1];
                            }
                        }
                    }
                    _ => {}
                }
            }

            if !designator.is_empty() {
                let code = designator.to_uppercase();
                out.push(
                    NavpointRecord {
                        code: code.clone(),
                        identifier: code.clone(),
                        kind: "fix".to_string(),
                        name,
                        latitude,
                        longitude,
                        point_type,
                        source: source.label().to_string(),
                        ..Default::default()
                    }
                    .normalized(),
                );
                if !identifier.is_empty() {
                    by_id.insert(
                        identifier,
                        AirwayPointRecord {
                            code,
                            raw_code: designator.to_uppercase(),
                            kind: "fix".to_string(),
                            latitude,
                            longitude,
                        },
                    );
                }
            }
        }
        Ok(())
    })?;
    Ok((out, by_id))
}

/// The radio fields of a navaid equipment (VOR, DME, NDB, TACAN,
/// Localizer features of AIXM 5.1): its frequency (MHz, kHz for an NDB)
/// and channel, its position, its declination and magnetic variation.
#[derive(Debug, Default, Clone)]
struct Equipment {
    /// The rank of its type in [`EQUIPMENT`]
    rank: usize,
    frequency: Option<f64>,
    channel: Option<String>,
    position: Option<(f64, f64)>,
    declination: Option<f64>,
    magnetic_variation: Option<f64>,
}

/// The types of equipment, the one giving its position to a navaid without
/// one first (the localizer of an ILS before its DME).
const EQUIPMENT: [&str; 5] = ["VOR", "NDB", "TACAN", "Localizer", "DME"];

/// The equipment features of a source, by identifier (none when the source
/// has none: EUROCONTROL publishes the navaids only).
fn parse_aixm_equipment(source: &dyn AixmSource) -> Result<HashMap<String, Equipment>, ThrustError> {
    let mut out = HashMap::new();
    for (rank, feature) in EQUIPMENT.into_iter().enumerate() {
        if !source.has(feature) {
            continue;
        }
        let tag = format!("aixm:{feature}");
        source.read(feature, &mut |document| {
            let mut reader = xml_reader(document);
            while find_node(&mut reader, vec![QName(tag.as_str())], None).is_ok() {
                let mut identifier = String::new();
                let mut equipment = Equipment {
                    rank,
                    ..Default::default()
                };
                let mut ghost = None;
                while let Ok(node) = find_node(
                    &mut reader,
                    vec![
                        QName("gml:identifier"),
                        QName("aixm:frequency"),
                        QName("aixm:ghostFrequency"),
                        QName("aixm:channel"),
                        QName("aixm:declination"),
                        QName("aixm:magneticVariation"),
                        QName("gml:pos"),
                    ],
                    Some(QName(tag.as_str())),
                ) {
                    let uom = node.attributes.get("uom").cloned();
                    let text = read_text(&mut reader, node.name)?;
                    let value = || -> Option<f64> {
                        let value: f64 = text.trim().parse().ok()?;
                        let ndb = feature == "NDB";
                        Some(match uom.as_deref().map(str::to_uppercase).as_deref() {
                            Some("KHZ") if !ndb => value / 1000.,
                            Some("MHZ") if ndb => value * 1000.,
                            _ => value,
                        })
                        .filter(|v| *v > 0.)
                    };
                    match node.name {
                        QName("gml:identifier") => identifier = text.trim().to_string(),
                        QName("aixm:frequency") => equipment.frequency = value(),
                        QName("aixm:ghostFrequency") => ghost = value(),
                        QName("aixm:channel") => equipment.channel = crate::data::navaid::parse_channel(&text),
                        QName("aixm:declination") => equipment.declination = text.trim().parse().ok(),
                        QName("aixm:magneticVariation") => equipment.magnetic_variation = text.trim().parse().ok(),
                        QName("gml:pos") if equipment.position.is_none() => {
                            equipment.position = parse_positions(&text).first().copied();
                        }
                        _ => {}
                    }
                }
                equipment.frequency = equipment.frequency.or(ghost);
                if !identifier.is_empty() {
                    out.insert(identifier, equipment);
                }
            }
            Ok(())
        })?;
    }
    Ok(out)
}

fn parse_aixm_navaids(source: &dyn AixmSource) -> Result<NavpointsWithRefIndex, ThrustError> {
    let equipment = parse_aixm_equipment(source)?;
    let mut out = Vec::new();
    let mut by_id: HashMap<String, AirwayPointRecord> = HashMap::new();
    source.read("Navaid", &mut |document| {
        let mut reader = xml_reader(document);
        while find_node(&mut reader, vec![QName("aixm:Navaid")], None).is_ok() {
            let mut identifier = String::new();
            let mut designator = None;
            let mut description = None;
            let mut point_type = None;
            let mut position: Option<(f64, f64)> = None;
            let mut components: Vec<String> = Vec::new();
            let mut status = None;
            let mut hours = None;
            while let Ok(node) = find_node(
                &mut reader,
                vec![
                    QName("gml:identifier"),
                    QName("aixm:designator"),
                    QName("aixm:type"),
                    QName("aixm:name"),
                    QName("aixm:ElevatedPoint"),
                    QName("aixm:theNavaidEquipment"),
                    QName("aixm:NavaidOperationalStatus"),
                ],
                Some(QName("aixm:Navaid")),
            ) {
                match node.name {
                    QName("gml:identifier") => identifier = read_text(&mut reader, node.name)?,
                    QName("aixm:designator") => designator = Some(read_text(&mut reader, node.name)?),
                    QName("aixm:type") => point_type = Some(read_text(&mut reader, node.name)?),
                    QName("aixm:name") => description = Some(read_text(&mut reader, node.name)?),
                    QName("aixm:theNavaidEquipment") => {
                        components.extend(href(&node));
                    }
                    QName("aixm:NavaidOperationalStatus") => {
                        while let Ok(inner) = find_node(
                            &mut reader,
                            vec![QName("aixm:operationalStatus"), QName("aixm:note")],
                            Some(node.name),
                        ) {
                            let text = read_text(&mut reader, inner.name)?.trim().to_string();
                            match inner.name {
                                QName("aixm:operationalStatus") if !text.is_empty() => status = Some(text),
                                QName("aixm:note") if !text.is_empty() => hours = Some(text),
                                _ => {}
                            }
                        }
                    }
                    QName("aixm:ElevatedPoint") => {
                        while let Ok(pos) = find_node(&mut reader, vec![QName("gml:pos")], Some(node.name)) {
                            let text = read_text(&mut reader, pos.name)?;
                            position = parse_positions(&text).first().copied().or(position);
                        }
                    }
                    _ => {}
                }
            }

            if let Some(code) = designator {
                let upper = code.to_uppercase();
                let mut parts: Vec<&Equipment> = components.iter().filter_map(|id| equipment.get(id)).collect();
                parts.sort_by_key(|p| p.rank);
                // the ILS of the United Kingdom have no position of their own
                let (latitude, longitude) = position
                    .or_else(|| parts.iter().find_map(|p| p.position))
                    .unwrap_or_default();
                out.push(
                    NavpointRecord {
                        code: upper.clone(),
                        identifier: upper.clone(),
                        kind: "navaid".to_string(),
                        name: Some(code),
                        latitude,
                        longitude,
                        description,
                        // the frequency of the VOR, NDB or localizer, else
                        // the ghost frequency of the DME
                        frequency: parts
                            .iter()
                            .filter(|p| p.channel.is_none())
                            .chain(parts.iter())
                            .find_map(|p| p.frequency),
                        channel: parts.iter().find_map(|p| p.channel.clone()),
                        declination: parts.iter().find_map(|p| p.declination),
                        magnetic_variation: parts.iter().find_map(|p| p.magnetic_variation),
                        point_type,
                        status,
                        hours,
                        source: source.label().to_string(),
                        ..Default::default()
                    }
                    .normalized(),
                );
                if !identifier.is_empty() {
                    by_id.insert(
                        identifier,
                        AirwayPointRecord {
                            code: upper.clone(),
                            raw_code: upper,
                            kind: "navaid".to_string(),
                            latitude,
                            longitude,
                        },
                    );
                }
            }
        }
        Ok(())
    })?;
    Ok((out, by_id))
}

fn parse_aixm_airways(
    source: &dyn AixmSource,
    points_by_id: &HashMap<String, AirwayPointRecord>,
) -> Result<Vec<AirwayRecord>, ThrustError> {
    let mut route_name_by_id: HashMap<String, String> = HashMap::new();
    source.read("Route", &mut |document| {
        let mut reader = xml_reader(document);
        while find_node(&mut reader, vec![QName("aixm:Route")], None).is_ok() {
            let mut identifier = String::new();
            let mut prefix = String::new();
            let mut second = String::new();
            let mut number = String::new();
            let mut multiple = String::new();
            while let Ok(node) = find_node(
                &mut reader,
                vec![
                    QName("gml:identifier"),
                    QName("aixm:designatorPrefix"),
                    QName("aixm:designatorSecondLetter"),
                    QName("aixm:designatorNumber"),
                    QName("aixm:multipleIdentifier"),
                ],
                Some(QName("aixm:Route")),
            ) {
                match node.name {
                    QName("gml:identifier") => identifier = read_text(&mut reader, node.name)?,
                    QName("aixm:designatorPrefix") => prefix = read_text(&mut reader, node.name)?,
                    QName("aixm:designatorSecondLetter") => second = read_text(&mut reader, node.name)?,
                    QName("aixm:designatorNumber") => number = read_text(&mut reader, node.name)?,
                    QName("aixm:multipleIdentifier") => multiple = read_text(&mut reader, node.name)?,
                    _ => {}
                }
            }
            if !identifier.is_empty() {
                route_name_by_id.insert(identifier, format!("{prefix}{second}{number}{multiple}").to_uppercase());
            }
        }
        Ok(())
    })?;

    let mut grouped: HashMap<String, Vec<(AirwayPointRecord, AirwayPointRecord)>> = HashMap::new();
    source.read("RouteSegment", &mut |document| {
        let mut reader = xml_reader(document);
        while find_node(&mut reader, vec![QName("aixm:RouteSegment")], None).is_ok() {
            let mut route_id: Option<String> = None;
            let mut start_id: Option<String> = None;
            let mut end_id: Option<String> = None;

            while let Ok(node) = find_node(
                &mut reader,
                vec![
                    QName("aixm:routeFormed"),
                    QName("aixm:start"),
                    QName("aixm:end"),
                    QName("aixm:pointChoice_fixDesignatedPoint"),
                    QName("aixm:pointChoice_navaidSystem"),
                    QName("aixm:extension"),
                    QName("aixm:annotation"),
                    QName("aixm:availability"),
                ],
                Some(QName("aixm:RouteSegment")),
            ) {
                let href_id = |key: &str| {
                    node.attributes
                        .get(key)
                        .map(|s| s.trim_start_matches("urn:uuid:").to_string())
                };
                match node.name {
                    QName("aixm:routeFormed") => route_id = href_id("xlink:href"),
                    QName("aixm:start") => {
                        while let Ok(point_node) = find_node(
                            &mut reader,
                            vec![
                                QName("aixm:pointChoice_fixDesignatedPoint"),
                                QName("aixm:pointChoice_navaidSystem"),
                            ],
                            Some(QName("aixm:start")),
                        ) {
                            start_id = point_node
                                .attributes
                                .get("xlink:href")
                                .map(|s| s.trim_start_matches("urn:uuid:").to_string());
                        }
                    }
                    QName("aixm:end") => {
                        while let Ok(point_node) = find_node(
                            &mut reader,
                            vec![
                                QName("aixm:pointChoice_fixDesignatedPoint"),
                                QName("aixm:pointChoice_navaidSystem"),
                            ],
                            Some(QName("aixm:end")),
                        ) {
                            end_id = point_node
                                .attributes
                                .get("xlink:href")
                                .map(|s| s.trim_start_matches("urn:uuid:").to_string());
                        }
                    }
                    _ => {}
                }
            }

            let Some(route_name) = route_id.and_then(|id| route_name_by_id.get(&id).cloned()) else {
                continue;
            };
            let Some(start) = start_id.and_then(|id| points_by_id.get(&id).cloned()) else {
                continue;
            };
            let Some(end) = end_id.and_then(|id| points_by_id.get(&id).cloned()) else {
                continue;
            };

            grouped.entry(route_name).or_default().push((start, end));
        }
        Ok(())
    })?;

    let mut airways = Vec::new();
    for (name, segments) in grouped {
        for points in chain(segments) {
            airways.push(AirwayRecord {
                name: name.clone(),
                source: source.label().to_string(),
                route_class: None,
                points,
            });
        }
    }
    Ok(airways)
}

/// The points of an airway, in order, from its segments in any order: each
/// segment is used once, in sequences of points walked from the ends of the
/// airway (a point where the airway forks starts or ends several sequences).
pub(crate) fn chain(segments: Vec<(AirwayPointRecord, AirwayPointRecord)>) -> Vec<Vec<AirwayPointRecord>> {
    let mut points: HashMap<String, AirwayPointRecord> = HashMap::new();
    let mut order: Vec<String> = Vec::new(); // first appearance, for stable output
    let mut edges: Vec<(String, String)> = Vec::new();
    let mut incident: HashMap<String, Vec<usize>> = HashMap::new();
    let mut known = std::collections::HashSet::new();
    for (start, end) in segments {
        if start.code == end.code {
            continue;
        }
        let key = if start.code < end.code {
            (start.code.clone(), end.code.clone())
        } else {
            (end.code.clone(), start.code.clone())
        };
        if !known.insert(key) {
            continue;
        }
        for point in [&start, &end] {
            if !points.contains_key(&point.code) {
                order.push(point.code.clone());
                points.insert(point.code.clone(), point.clone());
            }
            incident.entry(point.code.clone()).or_default().push(edges.len());
        }
        edges.push((start.code.clone(), end.code.clone()));
    }

    let mut used = vec![false; edges.len()];
    let mut parts = Vec::new();
    // first from the ends (a single segment), then from any point left
    let ends = order.iter().filter(|code| incident[*code].len() == 1);
    for start in ends.chain(order.iter()) {
        while let Some(&first) = incident[start].iter().find(|&&e| !used[e]) {
            let mut part = vec![points[start].clone()];
            let mut current = start.clone();
            let mut edge = Some(first);
            while let Some(e) = edge {
                used[e] = true;
                let (a, b) = &edges[e];
                current = if a == &current { b.clone() } else { a.clone() };
                part.push(points[&current].clone());
                edge = incident[&current].iter().find(|&&e| !used[e]).copied();
            }
            parts.push(part);
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(code: &str) -> AirwayPointRecord {
        AirwayPointRecord {
            code: code.to_string(),
            raw_code: code.to_string(),
            kind: "fix".to_string(),
            latitude: 0.0,
            longitude: 0.0,
        }
    }

    fn codes(parts: &[Vec<AirwayPointRecord>]) -> Vec<Vec<&str>> {
        parts
            .iter()
            .map(|p| p.iter().map(|x| x.code.as_str()).collect())
            .collect()
    }

    #[test]
    fn chain_segments_in_any_order() {
        let segments = vec![
            (point("C"), point("D")),
            (point("A"), point("B")),
            (point("B"), point("C")),
        ];
        let chained = chain(segments);
        let parts = codes(&chained);
        assert_eq!(parts.len(), 1);
        assert!(parts[0] == ["D", "C", "B", "A"] || parts[0] == ["A", "B", "C", "D"]);
    }

    #[test]
    fn chain_forks_use_each_segment_once() {
        // A - B - C, with a branch B - X
        let segments = vec![
            (point("B"), point("X")),
            (point("A"), point("B")),
            (point("B"), point("C")),
        ];
        let parts = chain(segments);
        let mut pairs: Vec<(String, String)> = parts
            .iter()
            .flat_map(|p| p.windows(2))
            .map(|w| {
                let (a, b) = (w[0].code.clone(), w[1].code.clone());
                if a < b {
                    (a, b)
                } else {
                    (b, a)
                }
            })
            .collect();
        pairs.sort();
        let expected: Vec<(String, String)> = [("A", "B"), ("B", "C"), ("B", "X")]
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        assert_eq!(pairs, expected);
        assert_eq!(parts.len(), 2);
    }

    #[test]
    fn chain_disjoint_parts() {
        let segments = vec![
            (point("A"), point("B")),
            (point("X"), point("Y")),
            (point("B"), point("C")),
        ];
        let chained = chain(segments);
        let mut parts = codes(&chained);
        parts.iter_mut().for_each(|p| {
            if p[0] > p[p.len() - 1] {
                p.reverse()
            }
        });
        parts.sort();
        assert_eq!(parts, vec![vec!["A", "B", "C"], vec!["X", "Y"]]);
    }

    /// The documents of a data set, by feature.
    struct Documents(HashMap<&'static str, String>);

    impl AixmSource for Documents {
        fn has(&self, feature: &str) -> bool {
            self.0.contains_key(feature)
        }

        fn read(
            &self,
            feature: &str,
            f: &mut dyn FnMut(&mut dyn std::io::BufRead) -> Result<(), ThrustError>,
        ) -> Result<(), ThrustError> {
            self.0.get(feature).map_or(Ok(()), |text| f(&mut text.as_bytes()))
        }

        fn label(&self) -> &str {
            "test"
        }
    }

    fn member(feature: &str, id: &str, content: &str) -> String {
        format!(
            r#"<m:hasMember><aixm:{feature}><gml:identifier>{id}</gml:identifier>{content}</aixm:{feature}></m:hasMember>"#
        )
    }

    fn at(position: &str) -> String {
        format!("<aixm:location><aixm:ElevatedPoint><gml:pos>{position}</gml:pos></aixm:ElevatedPoint></aixm:location>")
    }

    /// The name of the airport, not of the city it serves; the kind of the
    /// location indicators of cities.
    #[test]
    fn airports_named_and_typed() {
        let airport = |id: &str, content: &str| member("AirportHeliport", id, content);
        let text = format!(
            "<m:message>{}{}</m:message>",
            airport(
                "1",
                &format!(
                    "<aixm:name>ALGER / HOUARI BOUMEDIENE</aixm:name><aixm:locationIndicatorICAO>DAAG</aixm:locationIndicatorICAO>\
                     <aixm:type>AD</aixm:type><aixm:servedCity><aixm:City><aixm:name>ALGER</aixm:name></aixm:City></aixm:servedCity>{}",
                    at("36.69 3.21")
                )
            ),
            airport(
                "2",
                &format!(
                    "<aixm:name>BEIJING CITY</aixm:name><aixm:locationIndicatorICAO>ZBBB</aixm:locationIndicatorICAO>\
                     <aixm:type>OTHER</aixm:type>{}",
                    at("39.92 116.43")
                )
            ),
        );
        let source = Documents(HashMap::from([("AirportHeliport", text)]));
        let airports = parse_aixm_airports(&source).unwrap();
        assert_eq!(airports[0].name.as_deref(), Some("ALGER / HOUARI BOUMEDIENE"));
        assert_eq!(airports[0].kind.as_deref(), Some("airport"));
        assert_eq!(airports[1].kind.as_deref(), Some("other"));
    }

    #[test]
    fn navaids_with_their_equipment() {
        let document = |members: &[String]| format!("<m:message>{}</m:message>", members.concat());
        let navaid = |id: &str, kind: &str, code: &str, refs: [&str; 2], location: &str| {
            let refs = refs.map(|r| format!(r#"<aixm:theNavaidEquipment xlink:href="{r}"/>"#));
            let content = format!(
                "<aixm:type>{kind}</aixm:type><aixm:designator>{code}</aixm:designator>{}{location}",
                refs.concat()
            );
            member("Navaid", id, &content)
        };
        let source = Documents(HashMap::from([
            (
                "Navaid",
                document(&[
                    // as in Spain, the DME first
                    navaid("n1", "VOR_DME", "TST", ["#uuid.d1", "#uuid.v1"], &at("40.0 -3.0")),
                    // as in the United Kingdom: an ILS without position
                    navaid("n2", "ILS_DME", "ITS", ["urn:uuid:d2", "urn:uuid:l2"], ""),
                ]),
            ),
            (
                "VOR",
                document(&[member(
                    "VOR",
                    "v1",
                    &format!(
                        r#"<aixm:magneticVariation>-1.5</aixm:magneticVariation>{}<aixm:frequency uom="MHZ">115.2</aixm:frequency><aixm:declination>-2</aixm:declination>"#,
                        at("40.1 -3.1")
                    ),
                )]),
            ),
            (
                "DME",
                document(&[
                    member(
                        "DME",
                        "d1",
                        r#"<aixm:magneticVariation xsi:nil="true"/><aixm:channel>99X</aixm:channel>"#,
                    ),
                    member(
                        "DME",
                        "d2",
                        &format!("{}<aixm:channel>36X</aixm:channel>", at("51.0 0.1")),
                    ),
                ]),
            ),
            (
                "Localizer",
                document(&[member(
                    "Localizer",
                    "l2",
                    &format!(r#"<aixm:frequency uom="MHZ">109.9</aixm:frequency>{}"#, at("51.5 0.2")),
                )]),
            ),
        ]));
        let (points, by_id) = parse_aixm_navaids(&source).unwrap();
        let [vor, ils] = &points[..] else {
            panic!("{points:?}");
        };
        assert_eq!((vor.latitude, vor.longitude), (40.0, -3.0)); // its own position
        assert_eq!((vor.frequency, vor.channel.as_deref()), (Some(115.2), Some("99X")));
        assert_eq!((vor.declination, vor.magnetic_variation), (Some(-2.), Some(-1.5)));
        assert_eq!((ils.latitude, ils.longitude), (51.5, 0.2)); // the localizer
        assert_eq!((ils.frequency, ils.declination), (Some(109.9), None));
        assert_eq!(by_id["n2"].latitude, 51.5);
    }
}
