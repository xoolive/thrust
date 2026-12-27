//! AIXM 5.1.1 (Aeronautical Information Exchange Model) feature parsers.
//!
//! The parsers read the features of an AIXM document (airports and heliports,
//! designated points, navaids, routes and route segments, airspaces,
//! procedures and their legs) from any XML stream. Where the documents come
//! from is the business of an [`AixmSource`]:
//!
//! - [`crate::data::eurocontrol::aixm`]: a directory of zip files, one per
//!   feature type (`Route.BASELINE.zip`), as published by EUROCONTROL;
//! - [`crate::data::eaipchina`]: a zip archive per AIRAC cycle, with one XML
//!   file per feature type, as published by the AIS of China.

use std::collections::HashMap;
use std::io::BufRead;

use quick_xml::{events::Event, name::QName, Reader, XmlVersion};

use crate::error::ThrustError;

pub mod airport_heliport;
pub mod airspace;
pub mod arrival_leg;
pub mod dataset;
pub mod departure_leg;
pub mod designated_point;
pub mod geometry;
pub mod navaid;
pub mod route;
pub mod route_segment;
pub mod standard_instrument_arrival;
pub mod standard_instrument_departure;
pub mod terminal_leg;

/// Opens AIXM data: a directory of EUROCONTROL zip files, an archive of the
/// AIP data set of China, or a directory of such archives (the archive in
/// effect at `when`, or the latest one).
pub fn open(
    path: &std::path::Path,
    when: Option<chrono::DateTime<chrono::Utc>>,
) -> Result<Box<dyn AixmSource + Send + Sync>, ThrustError> {
    use crate::data::eaipchina::{EaipChinaArchive, EaipChinaArchives};
    use crate::data::eurocontrol::aixm::EurocontrolAixm;

    if path.is_file() {
        return Ok(Box::new(EaipChinaArchive::open(path)?));
    }
    if EurocontrolAixm::is_folder(path) {
        return Ok(Box::new(EurocontrolAixm::new(path)));
    }
    let archives = EaipChinaArchives::open(path)?;
    if !archives.is_empty() {
        let archive = match when {
            Some(when) => archives.at(when)?,
            None => archives.latest()?,
        };
        return Ok(Box::new(archive));
    }
    // as before: a directory of EUROCONTROL zip files, reporting missing files
    Ok(Box::new(EurocontrolAixm::new(path)))
}

/// A provider of AIXM documents: the XML documents holding the baseline
/// features of each type (e.g. "Route", "RouteSegment").
pub trait AixmSource: Sync {
    /// Whether the source holds features of a type.
    fn has(&self, feature: &str) -> bool;

    /// Calls `f` on each XML document holding the baseline features of a
    /// type (no document if the source has none).
    fn read(
        &self,
        feature: &str,
        f: &mut dyn FnMut(&mut dyn BufRead) -> Result<(), ThrustError>,
    ) -> Result<(), ThrustError>;

    /// A label for the records built from this source (e.g. "eurocontrol_aixm").
    fn label(&self) -> &str;
}

/// An AIXM feature parsed from the element of the same name.
pub trait AixmFeature: Sized {
    /// The name of the feature type (e.g. "Route"), also its XML element (aixm:Route).
    const FEATURE: &'static str;

    /// Parses the content of the feature element, the start tag being consumed.
    fn parse<R: BufRead>(reader: &mut Reader<R>) -> Result<Self, ThrustError>;

    /// The identifier of the feature (gml:identifier).
    fn identifier(&self) -> &str;
}

/// An XML reader for AIXM documents. Empty elements are read as a start and
/// an end tag, so that reading the text of a nil element
/// (`<aixm:name xsi:nil="true"/>`) does not run into the following elements.
pub(crate) fn xml_reader<R: BufRead>(reader: R) -> Reader<R> {
    let mut reader = Reader::from_reader(reader);
    reader.config_mut().expand_empty_elements = true;
    reader
}

/// Parses the features of a type in an XML document.
pub fn parse_document<T: AixmFeature, R: BufRead>(
    reader: R,
    features: &mut HashMap<String, T>,
) -> Result<(), ThrustError> {
    let tag = format!("aixm:{}", T::FEATURE);
    let mut reader = xml_reader(reader);
    while find_node(&mut reader, vec![QName(tag.as_str())], None).is_ok() {
        let feature = T::parse(&mut reader)?;
        features.insert(feature.identifier().to_string(), feature);
    }
    Ok(())
}

/// Parses the features of a type in a source, by identifier.
pub fn parse_features<T: AixmFeature>(source: &dyn AixmSource) -> Result<HashMap<String, T>, ThrustError> {
    let mut features = HashMap::new();
    source.read(T::FEATURE, &mut |reader| parse_document(reader, &mut features))?;
    Ok(features)
}

/// Parses the features of a type in a source if it has any, none otherwise.
pub fn parse_optional_features<T: AixmFeature>(source: &dyn AixmSource) -> Result<HashMap<String, T>, ThrustError> {
    if source.has(T::FEATURE) {
        parse_features(source)
    } else {
        Ok(HashMap::new())
    }
}

/// The feature type of an AIXM document (e.g. "Route"): the first element
/// in a member of the message (the document is read up to this element).
pub fn document_feature<R: BufRead>(document: R) -> Option<String> {
    let mut reader = Reader::from_reader(document);
    let mut buf = Vec::new();
    let mut in_member = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let qname = e.name();
                let name = qname.0;
                if in_member {
                    return name.strip_prefix("aixm:").map(str::to_string);
                }
                in_member = name.ends_with("hasMember");
            }
            Ok(Event::Eof) | Err(_) => return None,
            _ => (),
        }
        buf.clear();
    }
}

pub(crate) struct Node<'a> {
    name: QName<'a>,
    attributes: HashMap<String, String>,
}

pub(crate) fn find_node<'a, R: std::io::BufRead>(
    reader: &mut Reader<R>,
    lookup: Vec<QName<'a>>,
    end: Option<QName>,
) -> Result<Node<'a>, ThrustError> {
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                for elt in lookup.iter() {
                    if e.name() == *elt {
                        let mut attributes = HashMap::new();

                        for attr in e.attributes().with_checks(false) {
                            let attr = attr?;
                            let key = attr.key.0;
                            attributes.insert(
                                key.to_string(),
                                attr.normalized_value(XmlVersion::Implicit1_0)?.to_string(),
                            );
                        }

                        return Ok(Node { name: *elt, attributes });
                    }
                }
            }
            Ok(Event::Empty(ref e)) => {
                for elt in lookup.iter() {
                    if e.name() == *elt {
                        let mut attributes = HashMap::new();

                        for attr in e.attributes().with_checks(false) {
                            let attr = attr?;
                            let key = attr.key.0;
                            attributes.insert(
                                key.to_string(),
                                attr.normalized_value(XmlVersion::Implicit1_0)?.to_string(),
                            );
                        }

                        return Ok(Node { name: *elt, attributes });
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                if let Some(end) = end {
                    if e.name() == end {
                        break;
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(ThrustError::from(e)),
            _ => (),
        }
        buf.clear();
    }
    Err(ThrustError::ParseError("Node not found".to_string()))
}

pub(crate) fn read_text<R: std::io::BufRead>(reader: &mut Reader<R>, end: QName) -> Result<String, ThrustError> {
    let mut buf = Vec::new();
    let mut text = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Text(e)) => {
                let decoded = e.xml_content(XmlVersion::Implicit1_0);
                text.push_str(&decoded);
            }
            Ok(Event::End(e)) if e.name() == end => break,
            Ok(Event::Eof) => break,
            Err(e) => return Err(ThrustError::from(e)),
            _ => (),
        }
        buf.clear();
    }
    Ok(text)
}

pub fn read_attribute<R: std::io::BufRead>(
    reader: &mut Reader<R>,
    attr_name: QName,
) -> Result<Option<String>, ThrustError> {
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                for attr in e.attributes().with_checks(false) {
                    let attr = attr?;
                    if attr.key == attr_name {
                        return Ok(Some(attr.normalized_value(XmlVersion::Implicit1_0)?.to_string()));
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(ThrustError::from(e)),
            _ => (),
        }
        buf.clear();
    }
    Ok(None)
}
