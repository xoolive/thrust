//! Navigation points: the type of a navaid or fix ([`PointType`]), the
//! radio fields of a navaid (frequency, TACAN/DME channel, status), the
//! record of a point shared by every source ([`NavpointRecord`]), and the
//! completion of a point with the other sources ([`completed`]).
//!
//! Frequencies are in MHz, except those of an NDB, in kHz (as published).
//! The channel of a DME or a TACAN is paired with a VHF frequency
//! ([`channel_frequency`], [`frequency_channel`]): the frequency of a DME,
//! a TACAN, or a navaid with one (`VOR/DME`, `VORTAC`, `ILS/DME`) is the
//! paired VHF frequency, derived from its channel when not published.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The type of a navigation point: a navaid (VOR, DME…), or the kind of a
/// fix (waypoint, reporting point…).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PointType {
    Vor,
    VorDme,
    Vortac,
    Tacan,
    Dme,
    Ndb,
    NdbDme,
    Ils,
    IlsDme,
    Localizer,
    LocalizerDme,
    /// A marker beacon (outer, middle, inner, fan marker)
    Marker,
    /// An NDB with a marker beacon (locator)
    NdbMarker,
    /// A VOR test facility
    Vot,
    /// A fix of no other kind
    Fix,
    /// A waypoint (RNAV waypoint, AIXM `ICAO` designated point, NASR `WP`)
    Waypoint,
    /// A reporting point (compulsory or not)
    ReportingPoint,
    /// A point given by its coordinates (AIXM `COORD`)
    Coordinates,
    /// A computer navigation fix (AIXM and NASR `CNF`, `CN`)
    ComputerNavigationFix,
    /// A VFR reporting point
    Vfr,
    /// A military point (NASR `MW`, `MR`)
    Military,
    /// Another type, as published (upper case)
    Other(String),
}

impl PointType {
    /// The type of a point as published by any source: `VOR_DME`, `VOR-DME`,
    /// `VOR/DME`, `TCN`, `NDB_MKR`, `RNAV Way Point`, `WP`, `RP`, `ICAO`…
    /// None for an empty text, or a navaid of no known type (`NAVAID`, `NA`).
    pub fn parse(text: &str) -> Option<PointType> {
        let upper = text.trim().to_uppercase();
        if upper.is_empty() {
            return None;
        }
        let compact: String = upper.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        use PointType::*;
        Some(match compact.as_str() {
            // a navaid of no known type (DDR `NA`)
            "NA" | "NAVAID" => return None,
            "DB" => Fix,
            "VOR" | "DVOR" | "CVOR" => Vor,
            "VORDME" | "DVORDME" | "CVORDME" => VorDme,
            "VORTAC" | "DVORTAC" | "VORTACAN" => Vortac,
            "TACAN" | "TCN" => Tacan,
            "DME" => Dme,
            "NDB" | "MARINENDB" | "UHFNDB" | "LOCATOR" | "LO" => Ndb,
            "NDBDME" => NdbDme,
            "ILS" => Ils,
            "ILSDME" | "DMEILS" => IlsDme,
            "LOC" | "LOCALIZER" | "LOCALISER" => Localizer,
            "LOCDME" | "LOCALIZERDME" => LocalizerDme,
            "MKR" | "MARKER" | "FANMARKER" | "OM" | "MM" | "IM" => Marker,
            "NDBMKR" => NdbMarker,
            "VOT" => Vot,
            "FIX" | "POINT" => Fix,
            "WAYPOINT" | "WP" | "WPT" | "ICAO" | "RNAVWAYPOINT" | "RNAV" | "DESIGNED" => Waypoint,
            "RP" | "RPT" | "REPORTINGPOINT" | "MRPT" => ReportingPoint,
            "COORD" | "COORDINATES" => Coordinates,
            "CNF" | "CN" => ComputerNavigationFix,
            "VFR" | "VFRREPORTINGPOINT" => Vfr,
            "MW" | "MR" | "MILITARY" | "MTR" => Military,
            _ if upper.contains("REPORTING POINT") => ReportingPoint,
            _ if upper.contains("WAY POINT") || upper.contains("WAYPOINT") => Waypoint,
            _ => Other(upper),
        })
    }

    /// The canonical name of the type: `VOR`, `VOR/DME`, `VORTAC`, `TACAN`,
    /// `DME`, `NDB`, `NDB/DME`, `ILS`, `ILS/DME`, `LOC`, `LOC/DME`, `MARKER`,
    /// `NDB/MARKER`, `VOT`, `FIX`, `WAYPOINT`, `REPORTING`, `COORD`, `CNF`,
    /// `VFR`, `MILITARY`, or the type as published.
    pub fn as_str(&self) -> &str {
        use PointType::*;
        match self {
            Vor => "VOR",
            VorDme => "VOR/DME",
            Vortac => "VORTAC",
            Tacan => "TACAN",
            Dme => "DME",
            Ndb => "NDB",
            NdbDme => "NDB/DME",
            Ils => "ILS",
            IlsDme => "ILS/DME",
            Localizer => "LOC",
            LocalizerDme => "LOC/DME",
            Marker => "MARKER",
            NdbMarker => "NDB/MARKER",
            Vot => "VOT",
            Fix => "FIX",
            Waypoint => "WAYPOINT",
            ReportingPoint => "REPORTING",
            Coordinates => "COORD",
            ComputerNavigationFix => "CNF",
            Vfr => "VFR",
            Military => "MILITARY",
            Other(text) => text,
        }
    }

    /// Whether it is a radio navigation aid (not a fix).
    pub fn is_navaid(&self) -> bool {
        use PointType::*;
        matches!(
            self,
            Vor | VorDme
                | Vortac
                | Tacan
                | Dme
                | Ndb
                | NdbDme
                | Ils
                | IlsDme
                | Localizer
                | LocalizerDme
                | Marker
                | NdbMarker
                | Vot
        )
    }

    /// Whether it measures distances with a DME or a TACAN (a channel).
    pub fn has_channel(&self) -> bool {
        use PointType::*;
        matches!(self, VorDme | Vortac | Tacan | Dme | NdbDme | IlsDme | LocalizerDme)
    }

    /// Whether its frequency is a VHF frequency in MHz (the paired
    /// frequency of a DME or a TACAN), not that of an NDB in kHz.
    pub fn is_vhf(&self) -> bool {
        use PointType::*;
        matches!(
            self,
            Vor | VorDme | Vortac | Tacan | Dme | Ils | IlsDme | Localizer | LocalizerDme | Vot
        )
    }

    /// Whether it is an NDB (a frequency in kHz).
    pub fn is_ndb(&self) -> bool {
        matches!(self, PointType::Ndb | PointType::NdbDme | PointType::NdbMarker)
    }
}

impl fmt::Display for PointType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for PointType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for PointType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(PointType::parse(&text).unwrap_or(PointType::Other(text)))
    }
}

/// The VHF frequency (MHz) paired with a DME or TACAN channel (`82Y` →
/// 113.55), after the table of ICAO Annex 10, volume I: channels 17 to 59
/// from 108.00 MHz, 70 to 126 from 112.30 MHz, 1 to 16 from 134.40 MHz and
/// 60 to 69 from 133.30 MHz (the last two not for VOR or ILS), by steps of
/// 0.1 MHz, plus 0.05 MHz for a Y channel. None for another text.
pub fn channel_frequency(channel: &str) -> Option<f64> {
    let channel = parse_channel(channel)?;
    let (number, band) = channel.split_at(channel.len() - 1);
    let n: u32 = number.parse().ok()?;
    let base = match n {
        1..=16 => 13430 + 10 * n,
        17..=59 => 10800 + 10 * (n - 17),
        60..=69 => 13330 + 10 * (n - 60),
        70..=126 => 11230 + 10 * (n - 70),
        _ => return None,
    };
    let offset = if band == "Y" { 5 } else { 0 };
    Some(f64::from(base + offset) / 100.)
}

/// The DME or TACAN channel paired with a VHF frequency in MHz (113.55 →
/// `82Y`): the reverse of [`channel_frequency`]. None for a frequency not
/// in the table (e.g. 118.00 MHz, or a frequency not on a 50 kHz step).
pub fn frequency_channel(frequency: f64) -> Option<String> {
    let hundredths = (frequency * 100.).round();
    if (frequency * 100. - hundredths).abs() > 0.01 || hundredths < 0. {
        return None;
    }
    let hundredths = hundredths as u32;
    let (band, base) = match hundredths % 10 {
        0 => ("X", hundredths),
        5 => ("Y", hundredths - 5),
        _ => return None,
    };
    let n = match base {
        10800..=11220 => (base - 10800) / 10 + 17,
        11230..=11790 => (base - 11230) / 10 + 70,
        13330..=13420 => (base - 13330) / 10 + 60,
        13440..=13590 => (base - 13430) / 10,
        _ => return None,
    };
    Some(format!("{n}{band}"))
}

/// A DME or TACAN channel as published (`82Y`, `CH 95X`, `116.1 MHz (CH
/// 108X)`, `17x`), normalised (`95X`); None when there is none.
pub fn parse_channel(text: &str) -> Option<String> {
    let upper = text.to_uppercase();
    let bytes = upper.as_bytes();
    // a number of 1 to 3 digits followed by X or Y, not part of a word
    for (i, c) in bytes.iter().enumerate() {
        if !matches!(c, b'X' | b'Y') || i == 0 {
            continue;
        }
        if bytes.get(i + 1).is_some_and(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        let start = (0..i).rev().take_while(|&j| bytes[j].is_ascii_digit()).last();
        let Some(start) = start else { continue };
        if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'.') {
            continue;
        }
        let number: u32 = upper[start..i].parse().ok()?;
        if (1..=126).contains(&number) {
            return Some(format!("{number}{}", *c as char));
        }
    }
    None
}

/// A frequency as published (`114.8 MHz`, `332.5 kHz`, `116.1 MHz (CH
/// 108X)`, `113.45`, `1190`), in MHz, or in kHz for an NDB (`kind`). A
/// number without unit is in kHz for an NDB, in MHz otherwise. The
/// frequency of the transponder of a DME (962 to 1213 MHz) is not a
/// frequency of the navaid: None.
pub fn parse_frequency(text: &str, kind: Option<&PointType>) -> Option<f64> {
    let upper = text.to_uppercase();
    let number: String = upper
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let value: f64 = number.parse().ok()?;
    if value <= 0. {
        return None;
    }
    let rest = upper.trim_start()[number.len()..].trim_start();
    let ndb = kind.is_some_and(PointType::is_ndb);
    let value = if rest.starts_with("KHZ") {
        if ndb {
            value
        } else {
            value / 1000.
        }
    } else if rest.starts_with("MHZ") {
        if ndb {
            value * 1000.
        } else {
            value
        }
    } else {
        value
    };
    // a DME transponder frequency: not the paired frequency
    if !ndb && (960. ..=1215.).contains(&value) {
        return None;
    }
    Some(round_frequency(value))
}

/// A frequency rounded to the kHz (MHz) or the Hz (kHz), without the noise
/// of floating point arithmetic.
fn round_frequency(value: f64) -> f64 {
    (value * 1000.).round() / 1000.
}

/// Whether a navaid is in service, after its status as published: `true`
/// for an operational status (`OPERATIONAL`, `OPERATIONAL IFR`, `H24`…),
/// `false` for a status out of service (`UNSERVICEABLE`, `SHUTDOWN`,
/// `DECOMMISSIONED`, `WITHDRAWN`, `OUT OF SERVICE`, `U/S`…), None
/// otherwise.
pub fn in_service(status: &str) -> Option<bool> {
    let upper = status.trim().to_uppercase();
    if upper.is_empty() {
        return None;
    }
    let off = [
        "UNSERVICEABLE",
        "SHUTDOWN",
        "SHUT DOWN",
        "DECOMMISSION",
        "WITHDRAWN",
        "OUT OF SERVICE",
        "NOT OPERATIONAL",
        "U/S",
        "DISCONTINUED",
        "FALSE_INDICATION",
        "FALSE INDICATION",
    ];
    if off.iter().any(|word| upper.contains(word)) {
        return Some(false);
    }
    let on = ["OPERATIONAL", "IN SERVICE", "NORMAL", "ACTIVE"];
    if on.iter().any(|word| upper.contains(word)) {
        return Some(true);
    }
    None
}

/// A navigation point (navaid or fix) of any source.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NavpointRecord {
    /// The code to look the point up with (upper case)
    pub code: String,
    /// The identifier of the point in its source
    pub identifier: String,
    /// `navaid` or `fix`
    pub kind: String,
    pub name: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    pub description: Option<String>,
    /// MHz, or kHz for an NDB; for a DME or a TACAN, the paired VHF
    /// frequency
    pub frequency: Option<f64>,
    /// The type as published by the source (`VOR_DME`, `RNAV Way Point`…)
    pub point_type: Option<String>,
    pub region: Option<String>,
    /// The source of the record (`eurocontrol_aixm`, `faa_nasr`…)
    pub source: String,
    /// The type of the point
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub r#type: Option<PointType>,
    /// The channel of a DME or a TACAN (`82Y`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// The operational status, as published (`OPERATIONAL IFR`,
    /// `SHUTDOWN`, `UNSERVICEABLE`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The hours of service, as published (`H24`, `HO`, `HX`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<String>,
    /// Whether the navaid is in service (None: unknown)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_service: Option<bool>,
    /// The declination of the station, as published, in degrees (east
    /// positive): the direction of the zero radial of a VOR or a TACAN from
    /// true north. It may differ from the magnetic variation of the place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declination: Option<f64>,
    /// The magnetic variation at the navaid, as published, in degrees (east
    /// positive)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magnetic_variation: Option<f64>,
    /// The elevation of the station, in feet
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevation: Option<f64>,
    /// The range of the station, in nautical miles: its service volume as
    /// X-Plane publishes it (130 en route, 40, 25)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<f64>,
}

impl NavpointRecord {
    /// The record with its derived fields: its `type` from `point_type`
    /// (`FIX` for a fix of no known type), the paired frequency of its
    /// channel (or the channel of its frequency, for a navaid with a DME),
    /// `in_service` from its status.
    pub fn normalized(mut self) -> Self {
        if self.r#type.is_none() {
            self.r#type = self.point_type.as_deref().and_then(PointType::parse);
            if self.kind == "fix" && !self.r#type.as_ref().is_some_and(|t| !t.is_navaid()) {
                self.r#type = Some(PointType::Fix);
            }
        }
        self.channel = self.channel.as_deref().and_then(parse_channel);
        let kind = self.r#type.clone();
        if let Some(kind) = kind.filter(|k| !k.is_ndb() && (k.is_vhf() || k.has_channel())) {
            // a DME transponder frequency is no frequency of the navaid
            self.frequency = self.frequency.filter(|f| !(960. ..=1215.).contains(f));
            if self.frequency.is_none() {
                self.frequency = self.channel.as_deref().and_then(channel_frequency);
            }
            if self.channel.is_none() && kind.has_channel() {
                self.channel = self.frequency.and_then(frequency_channel);
            }
        }
        if self.in_service.is_none() {
            self.in_service = self.status.as_deref().and_then(in_service);
        }
        self
    }
}

/// The sources which are not official data (AIRAC): their navaids only
/// complete the frequency of an official navaid ([`completed`]).
pub const OPEN_SOURCES: [&str; 4] = ["xplane", "basic", "ourairports", "flightradar24"];

/// Whether a source is an official source (AIRAC data), not an open one
/// ([`OPEN_SOURCES`]).
pub fn is_official(source: &str) -> bool {
    !OPEN_SOURCES.contains(&source.to_lowercase().as_str())
}

/// The distance between two positions, in km.
fn distance_km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (p1, p2) = (a.0.to_radians(), b.0.to_radians());
    let (dp, dl) = (p2 - p1, (b.1 - a.1).to_radians());
    let h = (dp / 2.).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.).sin().powi(2);
    2. * 6371. * h.min(1.).sqrt().asin()
}

/// Whether the frequency of `other` can be the frequency of `candidate`: an
/// NDB in kHz for an NDB, a VHF frequency for a VHF navaid (a type unknown
/// on either side is not checked).
fn same_band(candidate: Option<&PointType>, other: Option<&PointType>) -> bool {
    match (candidate, other) {
        (Some(a), Some(b)) => a.is_ndb() == b.is_ndb(),
        _ => true,
    }
}

/// A point (`candidate`, the best one) completed with the other records of
/// the same code within `within_km` (1 km in traffic) of other sources, the
/// best first, as `completed()` in traffic:
///
/// - the official source wins on the type, the status and the channel: the
///   other official sources only fill what the candidate lacks;
/// - an open source ([`OPEN_SOURCES`], X-Plane) only fills the frequency,
///   and only when the candidate has neither frequency nor channel (and the
///   frequency is of the same band: no frequency of a VOR in MHz for an NDB
///   in kHz); it never changes the type (a DME is not made a VOR/DME).
///
/// The derived fields are then completed ([`NavpointRecord::normalized`]).
pub fn completed(candidate: &NavpointRecord, others: &[NavpointRecord], within_km: f64) -> NavpointRecord {
    let mut out = candidate.clone().normalized();
    let here = (candidate.latitude, candidate.longitude);
    let nearby = others.iter().filter(|other| {
        other.source != candidate.source
            && other.code.to_uppercase() == candidate.code.to_uppercase()
            && distance_km(here, (other.latitude, other.longitude)) <= within_km
    });
    for other in nearby {
        let other = other.clone().normalized();
        if is_official(&other.source) {
            macro_rules! fill {
                ($($field:ident),+) => {
                    $(if out.$field.is_none() && other.$field.is_some() {
                        out.$field = other.$field.clone();
                    })+
                };
            }
            fill!(
                r#type,
                channel,
                status,
                hours,
                in_service,
                description,
                region,
                magnetic_variation
            );
            if out.frequency.is_none()
                && other.frequency.is_some()
                && same_band(out.r#type.as_ref(), other.r#type.as_ref())
            {
                out.frequency = other.frequency;
            }
        }
        // a name rather than none, or than the code itself (EUROCONTROL),
        // from any source (the official ones come first)
        let named =
            |name: &Option<String>, code: &str| name.as_deref().is_some_and(|n| !n.trim().eq_ignore_ascii_case(code));
        if !named(&out.name, &out.code) && named(&other.name, &other.code) {
            out.name = other.name.clone();
        }
        // the declination, the elevation and the range of the station, from
        // any source: descriptive, not operational (the declination of a VOR
        // is not one of the DME next to it)
        let azimuth = |t: &Option<PointType>| !matches!(t, Some(PointType::Dme | PointType::IlsDme));
        if out.declination.is_none() && azimuth(&out.r#type) && azimuth(&other.r#type) {
            out.declination = other.declination;
        }
        if !matches!(out.kind.as_str(), "fix") {
            if out.elevation.is_none() {
                out.elevation = other.elevation;
            }
            if out.range.is_none() {
                out.range = other.range;
            }
        }
        if !is_official(&other.source)
            && out.frequency.is_none()
            && out.channel.is_none()
            && other.frequency.is_some()
            && same_band(out.r#type.as_ref(), other.r#type.as_ref())
        {
            out.frequency = other.frequency;
        }
    }
    out.normalized()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels() {
        assert_eq!(channel_frequency("82Y"), Some(113.55));
        assert_eq!(channel_frequency("117Y"), Some(117.05));
        assert_eq!(channel_frequency("17X"), Some(108.0));
        assert_eq!(channel_frequency("17Y"), Some(108.05));
        assert_eq!(channel_frequency("59X"), Some(112.2));
        assert_eq!(channel_frequency("70X"), Some(112.3));
        assert_eq!(channel_frequency("126Y"), Some(117.95));
        assert_eq!(channel_frequency("1X"), Some(134.4));
        assert_eq!(channel_frequency("16Y"), Some(135.95));
        assert_eq!(channel_frequency("60X"), Some(133.3));
        assert_eq!(channel_frequency("69Y"), Some(134.25));
        assert_eq!(channel_frequency("CH 95X"), Some(114.8));
        assert_eq!(channel_frequency("127X"), None);
        assert_eq!(channel_frequency("0X"), None);
        assert_eq!(channel_frequency("VOR"), None);
        // the table both ways
        for n in 1..=126 {
            for band in ["X", "Y"] {
                let channel = format!("{n}{band}");
                let frequency = channel_frequency(&channel).unwrap();
                assert_eq!(frequency_channel(frequency), Some(channel));
            }
        }
        assert_eq!(frequency_channel(113.55), Some("82Y".to_string()));
        assert_eq!(frequency_channel(118.0), None);
        assert_eq!(frequency_channel(113.57), None);
        assert_eq!(frequency_channel(134.3), None);
    }

    #[test]
    fn published_texts() {
        assert_eq!(parse_channel("CH 95X").as_deref(), Some("95X"));
        assert_eq!(parse_channel("116.1 MHz (CH 108X)").as_deref(), Some("108X"));
        assert_eq!(parse_channel("17x").as_deref(), Some("17X"));
        assert_eq!(parse_channel("VORTAC"), None);
        assert_eq!(parse_channel("150X"), None);
        let ndb = PointType::Ndb;
        let dme = PointType::Dme;
        assert_eq!(parse_frequency("114.8 MHz", None), Some(114.8));
        assert_eq!(parse_frequency("332.5 kHz", Some(&ndb)), Some(332.5));
        assert_eq!(parse_frequency("520", Some(&ndb)), Some(520.));
        assert_eq!(parse_frequency("116.1 MHz (CH 108X)", None), Some(116.1));
        assert_eq!(parse_frequency("1190", Some(&dme)), None);
        assert_eq!(parse_frequency("1175 MHz (CH 88X)", Some(&dme)), None);
        assert_eq!(parse_frequency("0", None), None);
        assert_eq!(parse_frequency("", None), None);
    }

    #[test]
    fn types() {
        assert_eq!(PointType::parse("VOR_DME"), Some(PointType::VorDme));
        assert_eq!(PointType::parse("VOR-DME"), Some(PointType::VorDme));
        assert_eq!(PointType::parse("vor/dme"), Some(PointType::VorDme));
        assert_eq!(PointType::parse("TCN"), Some(PointType::Tacan));
        assert_eq!(PointType::parse("ILS_DME"), Some(PointType::IlsDme));
        assert_eq!(PointType::parse("NDB_MKR"), Some(PointType::NdbMarker));
        assert_eq!(PointType::parse("FAN MARKER"), Some(PointType::Marker));
        assert_eq!(PointType::parse("RNAV Way Point"), Some(PointType::Waypoint));
        assert_eq!(
            PointType::parse("ATS/MET Reporting Point(Compulsory)"),
            Some(PointType::ReportingPoint)
        );
        assert_eq!(PointType::parse("RP   "), Some(PointType::ReportingPoint));
        assert_eq!(PointType::parse("NRS"), Some(PointType::Other("NRS".to_string())));
        assert_eq!(PointType::parse(" "), None);
        assert_eq!(PointType::VorDme.to_string(), "VOR/DME");
        let json = serde_json::to_string(&PointType::Vortac).unwrap();
        assert_eq!(json, "\"VORTAC\"");
        assert_eq!(
            serde_json::from_str::<PointType>("\"VOR-DME\"").unwrap(),
            PointType::VorDme
        );
        assert_eq!(in_service("OPERATIONAL IFR"), Some(true));
        assert_eq!(in_service("SHUTDOWN"), Some(false));
        assert_eq!(in_service("UNSERVICEABLE"), Some(false));
        assert_eq!(in_service("H24"), None);
    }

    fn navaid(source: &str, kind: &str, frequency: Option<f64>, channel: Option<&str>) -> NavpointRecord {
        NavpointRecord {
            code: "CGN".to_string(),
            identifier: "CGN".to_string(),
            kind: "navaid".to_string(),
            latitude: 49.02,
            longitude: 2.5,
            point_type: Some(kind.to_string()),
            frequency,
            channel: channel.map(str::to_string),
            source: source.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn normalized() {
        // the frequency of a channel, and the channel of a frequency
        let dme = navaid("sia_france", "DME", None, Some("82Y")).normalized();
        assert_eq!((dme.r#type, dme.frequency), (Some(PointType::Dme), Some(113.55)));
        let vor_dme = navaid("eaipchina", "VOR_DME", Some(114.8), None).normalized();
        assert_eq!(vor_dme.channel.as_deref(), Some("95X"));
        // no channel for a VOR alone
        assert_eq!(navaid("x", "VOR", Some(114.8), None).normalized().channel, None);
        // the transponder frequency of a TACAN (Japan): the paired one
        let tacan = navaid("aiploader", "TACAN", Some(984.), Some("23X")).normalized();
        assert_eq!(tacan.frequency, Some(108.6));
        // an NDB keeps its frequency in kHz
        let ndb = navaid("x", "NDB", Some(354.), None).normalized();
        assert_eq!((ndb.frequency, ndb.channel), (Some(354.), None));
        let fix = NavpointRecord {
            kind: "fix".to_string(),
            point_type: Some("WP".to_string()),
            ..Default::default()
        };
        assert_eq!(fix.normalized().r#type, Some(PointType::Waypoint));
        let fix = NavpointRecord {
            kind: "fix".to_string(),
            ..Default::default()
        };
        assert_eq!(fix.normalized().r#type, Some(PointType::Fix));
    }

    #[test]
    fn completion() {
        // EUROCONTROL: a DME without frequency nor channel
        let official = navaid("eurocontrol_aixm", "DME", None, None);
        // X-Plane: a VOR/DME at the same place
        let xplane = NavpointRecord {
            latitude: 49.021,
            ..navaid("xplane", "VOR/DME", Some(113.55), Some("82Y"))
        };
        let merged = completed(&official, std::slice::from_ref(&xplane), 1.);
        // the frequency only: the type stays DME, no channel from X-Plane
        assert_eq!(merged.r#type, Some(PointType::Dme));
        assert_eq!(merged.frequency, Some(113.55));
        assert_eq!(merged.channel.as_deref(), Some("82Y")); // derived

        // with a channel, X-Plane fills nothing
        let official = navaid("sia_france", "DME", None, Some("117Y"));
        let xplane = navaid("xplane", "DME", Some(117.1), None);
        let merged = completed(&official, &[xplane], 1.);
        assert_eq!(merged.frequency, Some(117.05));

        // an official source fills the type, status and channel missing
        let official = NavpointRecord {
            point_type: None,
            ..navaid("eurocontrol_ddr", "", None, None)
        };
        let other = NavpointRecord {
            status: Some("OPERATIONAL".to_string()),
            ..navaid("sia_france", "DME", Some(113.55), Some("82Y"))
        };
        let merged = completed(&official, &[other], 1.);
        assert_eq!(merged.r#type, Some(PointType::Dme));
        assert_eq!(merged.channel.as_deref(), Some("82Y"));
        assert_eq!(merged.in_service, Some(true));

        // the official type wins over another official one
        let official = navaid("faa_nasr", "DME", None, Some("82Y"));
        let other = navaid("eurocontrol_aixm", "VOR_DME", Some(113.55), Some("82Y"));
        assert_eq!(completed(&official, &[other], 1.).r#type, Some(PointType::Dme));

        // too far, another code, the same source, another band: nothing
        let official = navaid("eurocontrol_aixm", "NDB", None, None);
        let far = NavpointRecord {
            latitude: 50.,
            ..navaid("xplane", "NDB", Some(354.), None)
        };
        let other_code = NavpointRecord {
            code: "PGS".to_string(),
            ..navaid("xplane", "NDB", Some(354.), None)
        };
        let same_source = navaid("eurocontrol_aixm", "NDB", Some(354.), None);
        let vor = navaid("xplane", "VOR", Some(113.55), None);
        let merged = completed(&official, &[far, other_code, same_source, vor], 1.);
        assert_eq!(merged.frequency, None);
    }
}
