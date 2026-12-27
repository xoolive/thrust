//! Instrument procedures: the SIDs and STARs of every source, with their
//! legs and the attributes of each leg when the source publishes them (path
//! terminator, altitude and speed constraints, course, turn direction…).
//!
//! A [`ProcedureRecord`] is one variant of a procedure: a procedure
//! (`BOTPU3T` at `ZBTJ`) is published for one or several runways, and with
//! transitions (the part of a SID after its last common point, the part of
//! a STAR before its first one). A record without a `transition` is the
//! main part of the procedure (the body); a record with a `transition` is
//! the transition alone. [`resolve_procedures`] selects the records of a
//! query (designator, airport, runway, transition), and joins a body and a
//! transition when a transition is asked for: the same rules for every
//! source, and for the Python and the WebAssembly bindings.
//!
//! A procedure has two names: its `designator`, as published (`IDKEX5Y`,
//! `OSHIMA1A`), and the designator of the navigation databases
//! (`database_designator`, six characters at most: `IDKE5Y`, or `XAC1A`,
//! coded after the identifier of its first fix as in ICAO Annex 11,
//! Appendix 3), when it differs: given by the source, else derived by the
//! rule of ARINC 424 ([`coded_designator`]) when no other procedure of the
//! airport has the same one ([`fill_database_designators`]). A query
//! matches either name; flight plans file one or the other.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// The kind of a procedure: a departure.
pub const SID: &str = "SID";
/// The kind of a procedure: an arrival.
pub const STAR: &str = "STAR";
/// The kind of a procedure: an instrument approach (with its missed
/// approach, its legs flagged `missed`).
pub const APPROACH: &str = "APPROACH";

/// A constraint on the altitude or on the speed at a point (or along a leg):
/// `condition` is `at`, `at_or_above` (`lower` only), `at_or_below`
/// (`upper` only) or `between` (`lower` and `upper`); `None` when the text
/// as published could not be read. `unit` is `FT`, `FL` or `M` for an
/// altitude, `KT` or `KMH` for a speed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub struct Constraint {
    pub condition: Option<String>,
    pub lower: Option<f64>,
    pub upper: Option<f64>,
    pub unit: Option<String>,
    /// The constraint as published (`+FL160`, `-7000 +4000`, `GND/FL250`)
    pub text: String,
}

/// The condition of a constraint: at the value.
pub const AT: &str = "at";
/// The condition of a constraint: at or above the value.
pub const AT_OR_ABOVE: &str = "at_or_above";
/// The condition of a constraint: at or below the value.
pub const AT_OR_BELOW: &str = "at_or_below";
/// The condition of a constraint: between two values.
pub const BETWEEN: &str = "between";

fn number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

impl Constraint {
    /// Reads a constraint as published by aiploader and in the ARINC 424
    /// style: `5000` (at), `+5000` (at or above), `-5000` (at or below),
    /// `-7000 +4000` (between), `+FL160` (a flight level), `130` with the
    /// unit given apart (`M`), `250KT`. The text is kept when it cannot be
    /// read, without condition.
    pub fn parse(text: &str, unit: Option<&str>) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let unknown = || Constraint {
            text: text.to_string(),
            unit: unit.map(str::to_uppercase),
            ..Default::default()
        };
        // a value: sign, FL, digits, unit
        let read = |token: &str| -> Option<(char, f64, Option<String>)> {
            let token = token.to_uppercase();
            let (sign, rest) = match token.chars().next()? {
                c @ ('+' | '-') => (c, &token[1..]),
                _ => (' ', &token[..]),
            };
            let (level, rest) = match rest.strip_prefix("FL") {
                Some(rest) => (true, rest),
                None => (false, rest),
            };
            let digits = rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(rest.len());
            let value: f64 = rest[..digits].parse().ok()?;
            let suffix = rest[digits..].trim();
            let unit = if level {
                Some("FL".to_string())
            } else {
                match suffix {
                    "" => None,
                    "FT" | "M" | "KT" | "KMH" | "FL" => Some(suffix.to_string()),
                    "K" | "KTS" => Some("KT".to_string()),
                    "KM/H" => Some("KMH".to_string()),
                    _ => return None,
                }
            };
            Some((sign, value, unit))
        };
        let tokens: Vec<&str> = text.split_whitespace().collect();
        let values: Option<Vec<_>> = tokens.iter().map(|t| read(t)).collect();
        let Some(values) = values else {
            return Some(unknown());
        };
        let unit_of = |u: &Option<String>| u.clone().or_else(|| unit.map(str::to_uppercase));
        let condition = |c: &str| Some(c.to_string());
        let constraint = match &values[..] {
            [(sign, value, u)] => {
                let (condition, lower, upper) = match sign {
                    '+' => (condition(AT_OR_ABOVE), Some(*value), None),
                    '-' => (condition(AT_OR_BELOW), None, Some(*value)),
                    _ => (condition(AT), Some(*value), Some(*value)),
                };
                Constraint {
                    condition,
                    lower,
                    upper,
                    unit: unit_of(u),
                    text: text.to_string(),
                }
            }
            [a, b] if a.0 != b.0 && a.0 != ' ' && b.0 != ' ' => {
                let (low, high) = if a.0 == '+' { (a, b) } else { (b, a) };
                let (low_unit, high_unit) = (unit_of(&low.2), unit_of(&high.2));
                // a flight level and an altitude: both in feet
                let feet = |value: f64, u: &Option<String>| match u.as_deref() {
                    Some("FL") => value * 100.0,
                    _ => value,
                };
                let (lower, upper, unit) = if low_unit == high_unit {
                    (low.1, high.1, low_unit)
                } else {
                    (feet(low.1, &low_unit), feet(high.1, &high_unit), Some("FT".to_string()))
                };
                Constraint {
                    condition: condition(BETWEEN),
                    lower: Some(lower),
                    upper: Some(upper),
                    unit,
                    text: text.to_string(),
                }
            }
            _ => unknown(),
        };
        Some(constraint)
    }

    /// The constraint of the vertical limits of a leg, as in AIXM 5.1
    /// (EUROCONTROL publishes the limits of the legs of its procedures):
    /// `GND` and `UNL` are no limit, a value is in its unit (`FL`, `FT`,
    /// `M`), and the interpretation (`AT_LOWER`, `ABOVE_LOWER`,
    /// `BELOW_UPPER`, `BETWEEN`) is used when published.
    pub fn from_limits(
        lower: Option<(&str, Option<&str>)>,
        upper: Option<(&str, Option<&str>)>,
        interpretation: Option<&str>,
    ) -> Option<Self> {
        let value = |limit: Option<(&str, Option<&str>)>| -> Option<(f64, Option<String>)> {
            let (text, unit) = limit?;
            let value = text.trim().parse::<f64>().ok()?;
            Some((value, unit.map(str::to_uppercase)))
        };
        let label = |limit: Option<(&str, Option<&str>)>| {
            limit.map(|(text, unit)| match (text.trim().parse::<f64>(), unit) {
                (Ok(v), Some(u)) if u.eq_ignore_ascii_case("FL") => format!("FL{}", number(v)),
                (Ok(v), Some(u)) => format!("{} {}", number(v), u.to_uppercase()),
                _ => text.trim().to_uppercase(),
            })
        };
        let text = match (label(lower), label(upper)) {
            (Some(l), Some(u)) => format!("{l}/{u}"),
            (Some(l), None) => l,
            (None, Some(u)) => format!("/{u}"),
            (None, None) => return None,
        };
        let (low, high) = (value(lower), value(upper));
        // no limit at all (`GND/UNL`, published on most legs of
        // EUROCONTROL): no constraint
        let unlimited = |limit: Option<(&str, Option<&str>)>| {
            limit.is_none_or(|(text, _)| matches!(text.trim().to_uppercase().as_str(), "GND" | "SFC" | "UNL"))
        };
        if low.is_none() && high.is_none() && unlimited(lower) && unlimited(upper) {
            return None;
        }
        let to_feet = |(v, u): &(f64, Option<String>)| match u.as_deref() {
            Some("FL") => *v * 100.0,
            Some("M") => *v / 0.3048,
            _ => *v,
        };
        let condition = |c: &str| Some(c.to_string());
        let (condition, lower, upper, unit) = match (&low, &high) {
            (Some(l), Some(h)) => {
                let (lower, upper, unit) = if l.1 == h.1 {
                    (l.0, h.0, l.1.clone())
                } else {
                    (to_feet(l), to_feet(h), Some("FT".to_string()))
                };
                let c = match interpretation.map(str::to_uppercase).as_deref() {
                    Some("AT_LOWER") => condition(AT),
                    Some("ABOVE_LOWER") => condition(AT_OR_ABOVE),
                    Some("BELOW_UPPER") => condition(AT_OR_BELOW),
                    _ if lower == upper => condition(AT),
                    _ => condition(BETWEEN),
                };
                match c.as_deref() {
                    Some(AT) => (c, Some(lower), Some(lower), unit),
                    Some(AT_OR_ABOVE) => (c, Some(lower), None, unit),
                    Some(AT_OR_BELOW) => (c, None, Some(upper), unit),
                    _ => (c, Some(lower), Some(upper), unit),
                }
            }
            (Some(l), None) => {
                let c = match interpretation.map(str::to_uppercase).as_deref() {
                    Some("AT_LOWER") => condition(AT),
                    _ => condition(AT_OR_ABOVE),
                };
                let upper = (c.as_deref() == Some(AT)).then_some(l.0);
                (c, Some(l.0), upper, l.1.clone())
            }
            (None, Some(h)) => (condition(AT_OR_BELOW), None, Some(h.0), h.1.clone()),
            (None, None) => (None, None, None, None),
        };
        Some(Constraint {
            condition,
            lower,
            upper,
            unit,
            text,
        })
    }

    /// A speed limit as in AIXM 5.1: its value, unit and interpretation.
    pub fn from_speed(value: f64, unit: Option<&str>, interpretation: Option<&str>) -> Self {
        let unit = unit.map(|u| match u.to_uppercase().as_str() {
            "KM_H" | "KMH" => "KMH".to_string(),
            "KT" => "KT".to_string(),
            other => other.to_string(),
        });
        let (condition, lower, upper) = match interpretation.map(str::to_uppercase).as_deref() {
            Some("ABOVE_LOWER") => (AT_OR_ABOVE, Some(value), None),
            Some("AT_LOWER") => (AT, Some(value), Some(value)),
            _ => (AT_OR_BELOW, None, Some(value)),
        };
        let mut constraint = Constraint {
            condition: Some(condition.to_string()),
            lower,
            upper,
            unit,
            text: String::new(),
        };
        constraint.text = constraint.to_string();
        constraint
    }

    fn format_value(&self, value: f64) -> String {
        match self.unit.as_deref() {
            Some("FL") => format!("FL{}", number(value)),
            Some(unit) => format!("{} {}", number(value), unit.to_lowercase()),
            None => number(value),
        }
    }
}

impl std::fmt::Display for Constraint {
    /// `FL160`, `≥ 4000 ft`, `≤ 250 kt`, `4000–7000 ft`; the text as
    /// published when it could not be read.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.condition.as_deref(), self.lower, self.upper) {
            (Some(AT), Some(v), _) => write!(f, "{}", self.format_value(v)),
            (Some(AT_OR_ABOVE), Some(v), _) => write!(f, "≥ {}", self.format_value(v)),
            (Some(AT_OR_BELOW), _, Some(v)) => write!(f, "≤ {}", self.format_value(v)),
            (Some(BETWEEN), Some(l), Some(u)) => {
                if self.unit.as_deref() == Some("FL") {
                    write!(f, "FL{}–FL{}", number(l), number(u))
                } else {
                    write!(f, "{}–{}", number(l), self.format_value(u))
                }
            }
            _ => write!(f, "{}", self.text),
        }
    }
}

/// A leg of a procedure, in the order of flight: the point it ends at
/// (`fix`, with its position; none for a leg ending at an altitude, `CA`
/// or `VA`), and its attributes as published. A procedure with points only
/// (DDR, FAA NASR) has one leg per point, without attributes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub struct ProcedureLeg {
    /// The rank of the leg in the procedure, from 1
    pub sequence: u32,
    /// The ARINC 424 path terminator (`IF`, `TF`, `CA`, `DF`, `VA`…)
    pub path_terminator: Option<String>,
    pub fix: Option<String>,
    /// `fix`, `navaid`, `airport` or `runway`
    pub fix_kind: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub altitude: Option<Constraint>,
    pub speed: Option<Constraint>,
    /// The course (degrees, magnetic as published)
    pub course: Option<f64>,
    /// `L` (left) or `R` (right)
    pub turn: Option<String>,
    pub fly_over: bool,
    /// A leg of the missed approach
    pub missed: bool,
    /// The navigation specification (`RNAV1`, `RNP1`)
    pub navigation: Option<String>,
    /// The length of the leg (NM)
    pub distance: Option<f64>,
    /// The centre of the arc of a radius to fix leg (`RF`), and its radius (NM)
    pub center: Option<String>,
    pub radius: Option<f64>,
    /// The time of the leg (minutes; the outbound leg of a holding)
    pub time: Option<f64>,
    /// As published (`or by ATC`)
    pub remarks: Option<String>,
    /// The recommended navaid (ARINC 424), and the bearing (`theta`,
    /// degrees) and the distance (`rho`, NM) of the fix from it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub navaid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theta: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rho: Option<f64>,
    /// The vertical angle (degrees, negative when descending)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical_angle: Option<f64>,
}

impl ProcedureLeg {
    /// The position of the end of the leg, if any.
    pub fn position(&self) -> Option<(f64, f64)> {
        Some((self.latitude?, self.longitude?))
    }

    fn same_point(&self, other: &ProcedureLeg) -> bool {
        self.fix.is_some()
            && self.fix == other.fix
            && match (self.position(), other.position()) {
                (Some((a, b)), Some((c, d))) => (a - c).abs() < 0.05 && (b - d).abs() < 0.05,
                _ => true,
            }
    }
}

/// A procedure (SID or STAR), or one of its variants: for runways, and the
/// main part of the procedure or one of its transitions (see the module).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(optional_fields))]
pub struct ProcedureRecord {
    /// `SID`, `STAR` or `APPROACH`
    pub kind: String,
    /// The designator as published (`IDKEX5Y`, `OSHIMA1A`)
    pub designator: String,
    /// The designator of the navigation databases (six characters at
    /// most), when it differs from `designator`: `IDKE5Y`, `XAC1A`
    #[serde(default)]
    pub database_designator: Option<String>,
    /// The ICAO code of the airport, if known
    pub airport: Option<String>,
    /// The runways the procedure is published for (`34L`); empty when the
    /// source does not say (EUROCONTROL, DDR) or for a transition
    pub runways: Vec<String>,
    /// The name of the transition, for a transition (or a procedure joined
    /// with its transition)
    pub transition: Option<String>,
    pub source: String,
    pub legs: Vec<ProcedureLeg>,
}

/// A runway as `09L`: without `RWY`, with two digits.
pub fn normalize_runway(runway: &str) -> String {
    let upper = runway.trim().to_uppercase();
    let upper = upper
        .strip_prefix("RWY")
        .or_else(|| upper.strip_prefix("RW"))
        .unwrap_or(&upper)
        .trim()
        .to_string();
    let digits = upper.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 1 {
        format!("0{upper}")
    } else {
        upper
    }
}

/// Whether a runway asked for (`34`, `34L`) is a runway of a procedure
/// (`34L`): the same runway, or `34` for any of `34L`, `34C`, `34R` (and
/// conversely, a procedure published for `34`).
pub fn same_runway(asked: &str, published: &str) -> bool {
    let (a, b) = (normalize_runway(asked), normalize_runway(published));
    if a == b {
        return true;
    }
    let digits = |s: &str| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>();
    let bare = |s: &str| s.len() == digits(s).len();
    (bare(&a) || bare(&b)) && !digits(&a).is_empty() && digits(&a) == digits(&b)
}

/// A designator compared: upper case, letters and digits only (`BOTPU-3T`
/// is `BOTPU3T`).
pub fn normalize_designator(designator: &str) -> String {
    designator
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_uppercase()
}

/// The designator of the navigation databases for a published designator
/// of more than six characters, by the rule of ARINC 424 (5.9): the name of
/// the point cut so that, with its number and letter, the designator has
/// six characters (`IDKEX5Y` is `IDKE5Y`, `ABADI1J` is `ABAD1J`); `None`
/// for a designator of six characters or less, or not made of a name, a
/// number and maybe a letter (`OSHIMA NIGHT ARRIVAL`).
pub fn coded_designator(designator: &str) -> Option<String> {
    let designator = normalize_designator(designator);
    if designator.len() <= 6 {
        return None;
    }
    let letters = designator.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    let suffix = &designator[letters..];
    let mut chars = suffix.chars();
    let valid = letters >= 2
        && chars.next().is_some_and(|c| c.is_ascii_digit())
        && match (chars.next(), chars.next()) {
            (None, _) => true,
            (Some(c), None) => c.is_ascii_alphabetic(),
            _ => false,
        };
    if !valid {
        return None;
    }
    Some(format!("{}{suffix}", &designator[..6 - suffix.len()]))
}

/// Set the designator of the navigation databases of the records which do
/// not have one ([`coded_designator`]), unless it is ambiguous: another
/// procedure of the same airport and kind has this name, or would have it.
pub fn fill_database_designators<'a>(records: impl IntoIterator<Item = &'a mut ProcedureRecord>) {
    let mut records: Vec<&mut ProcedureRecord> = records.into_iter().collect();
    type Key = (Option<String>, String);
    let key = |r: &ProcedureRecord| -> Key {
        (
            r.airport.as_ref().map(|a| a.trim().to_uppercase()),
            r.kind.to_uppercase(),
        )
    };
    // the published designators of each name, by airport and kind
    let mut names: HashMap<(Key, String), HashSet<String>> = HashMap::new();
    for r in &records {
        let long = normalize_designator(&r.designator);
        let short = r
            .database_designator
            .as_deref()
            .map(normalize_designator)
            .or_else(|| coded_designator(&r.designator));
        names.entry((key(r), long.clone())).or_default().insert(long.clone());
        if let Some(short) = short {
            names.entry((key(r), short)).or_default().insert(long);
        }
    }
    for r in records.iter_mut().filter(|r| r.database_designator.is_none()) {
        let Some(short) = coded_designator(&r.designator) else {
            continue;
        };
        if names.get(&(key(r), short.clone())).is_some_and(|d| d.len() == 1) {
            r.database_designator = Some(short);
        }
    }
}

impl ProcedureRecord {
    /// Whether the procedure has a name (its designator or the designator
    /// of the navigation databases, compared as [`normalize_designator`]),
    /// `designator` being normalized.
    pub fn is_named(&self, designator: &str) -> bool {
        normalize_designator(&self.designator) == designator
            || self
                .database_designator
                .as_deref()
                .is_some_and(|d| normalize_designator(d) == designator)
    }

    /// The designator, with the designator of the navigation databases
    /// when there is one: `IDKEX5Y/IDKE5Y`.
    pub fn names(&self) -> String {
        match &self.database_designator {
            Some(short) if normalize_designator(short) != normalize_designator(&self.designator) => {
                format!("{}/{short}", self.designator)
            }
            _ => self.designator.clone(),
        }
    }

    /// Whether the procedure is a departure.
    pub fn is_sid(&self) -> bool {
        self.kind.eq_ignore_ascii_case(SID)
    }

    /// Whether the procedure is published for a runway (`None` when the
    /// source does not say).
    pub fn serves(&self, runway: &str) -> Option<bool> {
        if self.runways.is_empty() {
            return None;
        }
        Some(self.runways.iter().any(|r| same_runway(runway, r)))
    }

    /// The legs ending at a point, with its position.
    pub fn points(&self) -> impl Iterator<Item = &ProcedureLeg> {
        self.legs
            .iter()
            .filter(|leg| leg.fix.is_some() && leg.position().is_some())
    }

    /// A short description: `BOTPU3T (SID ZBTJ RWY 34L)`, `IDKEX5Y/IDKE5Y
    /// (SID ZBAA RWY 01)`.
    pub fn label(&self) -> String {
        let mut parts = vec![self.kind.clone()];
        if let Some(airport) = &self.airport {
            parts.push(airport.clone());
        }
        if !self.runways.is_empty() {
            parts.push(format!("RWY {}", self.runways.join("/")));
        }
        if let Some(transition) = &self.transition {
            parts.push(format!("transition {transition}"));
        }
        format!("{} ({})", self.names(), parts.join(" "))
    }

    /// The procedure joined with one of its transitions: the transition
    /// after a SID, before a STAR; their common point once (the leg of the
    /// body is kept, with its attributes).
    pub fn join(&self, transition: &ProcedureRecord) -> ProcedureRecord {
        let legs = join_legs(self.is_sid(), &self.legs, &transition.legs, |a, b| a.same_point(b));
        let mut joined = self.clone();
        joined.transition = transition.transition.clone();
        joined.legs = legs
            .into_iter()
            .enumerate()
            .map(|(i, mut leg)| {
                leg.sequence = i as u32 + 1;
                leg
            })
            .collect();
        joined
    }
}

/// The legs of a procedure joined with the legs of a transition: the
/// transition after the body of a SID, before the body of a STAR, their
/// common point once (the leg of the body is kept).
pub fn join_legs<T: Clone>(sid: bool, body: &[T], transition: &[T], same: impl Fn(&T, &T) -> bool) -> Vec<T> {
    if sid {
        let skip = match (body.last(), transition.first()) {
            (Some(a), Some(b)) if same(a, b) => 1,
            _ => 0,
        };
        body.iter().chain(transition.iter().skip(skip)).cloned().collect()
    } else {
        let keep = match (transition.last(), body.first()) {
            (Some(a), Some(b)) if same(a, b) => transition.len() - 1,
            _ => transition.len(),
        };
        transition[..keep].iter().chain(body.iter()).cloned().collect()
    }
}

/// A query of procedures: designator, kind (`SID` or `STAR`, any if
/// `None`), and optionally the airport (ICAO code), the runway and the
/// transition.
#[derive(Clone, Debug, Default)]
pub struct ProcedureQuery<'a> {
    pub designator: &'a str,
    pub kind: Option<&'a str>,
    pub airport: Option<&'a str>,
    pub runway: Option<&'a str>,
    pub transition: Option<&'a str>,
}

/// A procedure selected by a query, as indices in the list of records: a
/// body, joined with a transition when there is one (or a transition
/// alone, `body` being `None`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Selection {
    pub body: Option<usize>,
    pub transition: Option<usize>,
}

/// The procedures of a query among records (by index; see
/// [`resolve_procedures`] for the rules). With `all_transitions`, the
/// bodies are also joined with each of their transitions when no
/// transition is asked for (to look for a route going through a
/// transition).
pub fn select_procedures(
    records: &[&ProcedureRecord],
    query: &ProcedureQuery,
    all_transitions: bool,
) -> Vec<Selection> {
    let designator = normalize_designator(query.designator);
    let matching: Vec<usize> = (0..records.len())
        .filter(|&i| {
            let r = records[i];
            r.is_named(&designator)
                && query.kind.is_none_or(|k| r.kind.eq_ignore_ascii_case(k))
                && query.airport.is_none_or(|a| {
                    r.airport
                        .as_deref()
                        .is_some_and(|b| b.trim().eq_ignore_ascii_case(a.trim()))
                })
        })
        .collect();
    let (bodies, transitions): (Vec<usize>, Vec<usize>) =
        matching.iter().partition(|&&i| records[i].transition.is_none());
    // a source with transitions only (no main part of the procedure)
    let transitions_only = bodies.is_empty();

    // the runway: the bodies published for it, else those of a source
    // which does not say (EUROCONTROL), the runway being unknown
    let bodies: Vec<usize> = match query.runway {
        None => bodies,
        Some(runway) => {
            let served: Vec<usize> = bodies
                .iter()
                .copied()
                .filter(|&i| records[i].serves(runway) == Some(true))
                .collect();
            if served.is_empty() {
                bodies
                    .into_iter()
                    .filter(|&i| records[i].serves(runway).is_none())
                    .collect()
            } else {
                served
            }
        }
    };
    let same_place = |a: &ProcedureRecord, b: &ProcedureRecord| a.airport == b.airport && a.kind == b.kind;
    let transitions_of = |body: usize| -> Vec<usize> {
        transitions
            .iter()
            .copied()
            .filter(|&t| same_place(records[body], records[t]))
            .filter(|&t| query.runway.is_none() || records[t].serves(query.runway.unwrap_or("")) != Some(false))
            .collect()
    };

    let mut out: Vec<Selection> = vec![];
    match query.transition {
        Some(name) => {
            let named = |t: &usize| {
                records[*t]
                    .transition
                    .as_deref()
                    .is_some_and(|n| normalize_designator(n) == normalize_designator(name))
            };
            if transitions_only {
                out.extend(transitions.iter().filter(|t| named(t)).map(|&t| Selection {
                    body: None,
                    transition: Some(t),
                }));
            }
            for &body in &bodies {
                for t in transitions_of(body).into_iter().filter(named) {
                    out.push(Selection {
                        body: Some(body),
                        transition: Some(t),
                    });
                }
            }
        }
        None => {
            for &body in &bodies {
                out.push(Selection {
                    body: Some(body),
                    transition: None,
                });
                if all_transitions {
                    for t in transitions_of(body) {
                        out.push(Selection {
                            body: Some(body),
                            transition: Some(t),
                        });
                    }
                }
            }
            if transitions_only {
                out.extend(transitions.iter().map(|&t| Selection {
                    body: None,
                    transition: Some(t),
                }));
            }
        }
    }
    out
}

/// The procedure of a selection: a body, joined with its transition.
pub fn selected(records: &[&ProcedureRecord], selection: Selection) -> Option<ProcedureRecord> {
    match (selection.body, selection.transition) {
        (Some(b), Some(t)) => Some(records[b].join(records[t])),
        (Some(b), None) => Some(records[b].clone()),
        (None, Some(t)) => Some(records[t].clone()),
        (None, None) => None,
    }
}

/// The procedures of a query, the same for every source and binding:
///
/// - the designator is compared in upper case, letters and digits only,
///   with the designator as published or the designator of the navigation
///   databases (`IDKEX5Y` or `IDKE5Y`, `OSHIMA1A` or `XAC1A`); the kind (`SID`, `STAR`) and the airport (ICAO code) when given;
/// - with a runway, the procedures published for this runway (`34` stands
///   for `34L`, `34C` and `34R`); if none, those of a source which does
///   not publish runways (EUROCONTROL, DDR);
/// - without transition, the main parts of the procedures (or the
///   transitions, when a source has nothing else); with a transition, each
///   main part joined with the transition of this name;
/// - all of them, in their order in the records, without duplicates (the
///   same airport, runways, transition and points): the caller decides
///   what an ambiguous query means.
pub fn resolve_procedures(records: &[ProcedureRecord], query: &ProcedureQuery) -> Vec<ProcedureRecord> {
    let refs: Vec<&ProcedureRecord> = records.iter().collect();
    let mut seen = HashSet::new();
    select_procedures(&refs, query, false)
        .into_iter()
        .filter_map(|s| selected(&refs, s))
        .filter(|p| {
            let points: Vec<String> = p
                .legs
                .iter()
                .map(|l| {
                    format!(
                        "{:?}{:?}{:?}",
                        l.path_terminator,
                        l.fix,
                        l.altitude.as_ref().map(|a| &a.text)
                    )
                })
                .collect();
            seen.insert((p.airport.clone(), p.runways.clone(), p.transition.clone(), points))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leg(fix: &str, lat: f64) -> ProcedureLeg {
        ProcedureLeg {
            fix: Some(fix.to_string()),
            latitude: Some(lat),
            longitude: Some(117.0),
            ..Default::default()
        }
    }

    fn procedure(kind: &str, runways: &[&str], transition: Option<&str>, fixes: &[&str]) -> ProcedureRecord {
        ProcedureRecord {
            kind: kind.to_string(),
            designator: "BOTPU3T".to_string(),
            database_designator: None,
            airport: Some("ZBTJ".to_string()),
            runways: runways.iter().map(|r| r.to_string()).collect(),
            transition: transition.map(String::from),
            source: "test".to_string(),
            legs: fixes
                .iter()
                .map(|f| leg(f, 39.0 + f.bytes().map(f64::from).sum::<f64>() / 1000.0))
                .collect(),
        }
    }

    #[test]
    fn database_designators() {
        assert_eq!(coded_designator("IDKEX5Y").as_deref(), Some("IDKE5Y"));
        assert_eq!(coded_designator("abadi-1j").as_deref(), Some("ABAD1J"));
        assert_eq!(coded_designator("OSHIMA1A").as_deref(), Some("OSHI1A"));
        assert_eq!(coded_designator("TOPSIDE2").as_deref(), Some("TOPSI2"));
        assert_eq!(coded_designator("BOTPU3T"), Some("BOTP3T".to_string()));
        assert_eq!(coded_designator("LBSTA8"), None);
        assert_eq!(coded_designator("XAC1A"), None);
        assert_eq!(coded_designator("OSHIMA NIGHT ARRIVAL"), None);
        assert_eq!(coded_designator("ABCDEF12"), None);

        let named = |designator: &str, short: Option<&str>| ProcedureRecord {
            designator: designator.to_string(),
            database_designator: short.map(String::from),
            ..procedure(SID, &["01"], None, &["IDKEX"])
        };
        let mut records = vec![
            // given by the source
            named("OSHIMA1A", Some("XAC1A")),
            // derived
            named("IDKEX5Y", None),
            // ambiguous: two procedures of the airport would be ABCD1A
            named("ABCDE1A", None),
            named("ABCDF1A", None),
            // ambiguous: a procedure of this name is published
            named("FGHIJ2B", None),
            named("FGHI2B", None),
            // six characters: nothing to derive
            named("VAMOS4", None),
        ];
        let mut elsewhere = named("ABCDG1A", None);
        elsewhere.airport = Some("ZBAA".to_string());
        records.push(elsewhere);
        fill_database_designators(records.iter_mut());
        let shorts: Vec<_> = records.iter().map(|r| r.database_designator.as_deref()).collect();
        assert_eq!(
            shorts,
            [
                Some("XAC1A"),
                Some("IDKE5Y"),
                None,
                None,
                None,
                None,
                None,
                Some("ABCD1A")
            ]
        );
        assert_eq!(records[1].label(), "IDKEX5Y/IDKE5Y (SID ZBTJ RWY 01)");

        // a query matches either name
        let query = |designator| ProcedureQuery {
            designator,
            airport: Some("ZBTJ"),
            ..Default::default()
        };
        for name in ["XAC1A", "oshima1a", "OSHIMA-1A"] {
            let found = resolve_procedures(&records, &query(name));
            assert_eq!(found.len(), 1, "{name}");
            assert_eq!(found[0].designator, "OSHIMA1A");
        }
        assert_eq!(resolve_procedures(&records, &query("IDKE5Y"))[0].designator, "IDKEX5Y");
        assert_eq!(resolve_procedures(&records, &query("IDKEX5Y"))[0].designator, "IDKEX5Y");
        assert!(resolve_procedures(&records, &query("ABCD1A")).is_empty());
        assert_eq!(resolve_procedures(&records, &query("FGHI2B"))[0].designator, "FGHI2B");
    }

    #[test]
    fn constraints() {
        let c = Constraint::parse("+FL160", None).unwrap();
        assert_eq!(c.condition.as_deref(), Some(AT_OR_ABOVE));
        assert_eq!((c.lower, c.upper, c.unit.as_deref()), (Some(160.), None, Some("FL")));
        assert_eq!(c.to_string(), "≥ FL160");

        let c = Constraint::parse("130", Some("M")).unwrap();
        assert_eq!(c.condition.as_deref(), Some(AT));
        assert_eq!(c.to_string(), "130 m");

        let c = Constraint::parse("-205", Some("KT")).unwrap();
        assert_eq!((c.condition.as_deref(), c.upper), (Some(AT_OR_BELOW), Some(205.)));
        assert_eq!(c.to_string(), "≤ 205 kt");

        let c = Constraint::parse("-7000 +4000", Some("FT")).unwrap();
        assert_eq!(c.condition.as_deref(), Some(BETWEEN));
        assert_eq!((c.lower, c.upper), (Some(4000.), Some(7000.)));
        assert_eq!(c.to_string(), "4000–7000 ft");

        let c = Constraint::parse("-23 0", Some("KT")).unwrap();
        assert_eq!((c.condition.as_deref(), c.text.as_str()), (None, "-23 0"));
        assert_eq!(c.to_string(), "-23 0");
        assert!(Constraint::parse(" ", None).is_none());
    }

    #[test]
    fn limits() {
        let c = Constraint::from_limits(Some(("GND", Some("FL"))), Some(("250", Some("FL"))), None).unwrap();
        assert_eq!((c.condition.as_deref(), c.upper), (Some(AT_OR_BELOW), Some(250.)));
        assert_eq!((c.text.as_str(), c.to_string().as_str()), ("GND/FL250", "≤ FL250"));
        let c = Constraint::from_limits(Some(("115", Some("FL"))), Some(("240", Some("FL"))), None).unwrap();
        assert_eq!(c.to_string(), "FL115–FL240");
        let c = Constraint::from_limits(Some(("195", Some("FL"))), Some(("UNL", Some("FL"))), None).unwrap();
        assert_eq!(c.to_string(), "≥ FL195");
        let c = Constraint::from_limits(Some(("3000", Some("FT"))), None, Some("AT_LOWER")).unwrap();
        assert_eq!(c.to_string(), "3000 ft");
        assert!(Constraint::from_limits(None, None, None).is_none());
        let unlimited = Constraint::from_limits(Some(("GND", Some("FT"))), Some(("UNL", Some("FL"))), None);
        assert!(unlimited.is_none());
        assert_eq!(Constraint::from_speed(210., Some("KT"), None).to_string(), "≤ 210 kt");
    }

    #[test]
    fn runways() {
        assert!(same_runway("34L", "RWY34L"));
        assert!(same_runway("34", "34L"));
        assert!(same_runway("34L", "34"));
        assert!(!same_runway("34L", "34R"));
        assert!(same_runway("9L", "09L"));
        assert!(!same_runway("16L", "34L"));
    }

    #[test]
    fn selection() {
        let records = vec![
            procedure(SID, &["34L"], None, &["TJ896", "BOTPU"]),
            procedure(SID, &["34R"], None, &["TJ896", "BOTPU"]),
            procedure(SID, &["16L", "16R"], None, &["TJ801", "BOTPU"]),
            procedure(SID, &[], Some("AAA"), &["BOTPU", "AAA"]),
        ];
        let query = |airport, runway, transition| ProcedureQuery {
            designator: "botpu-3t",
            kind: Some(SID),
            airport,
            runway,
            transition,
        };
        assert_eq!(resolve_procedures(&records, &query(None, None, None)).len(), 3);
        assert!(resolve_procedures(&records, &query(Some("ZBAA"), None, None)).is_empty());
        let found = resolve_procedures(&records, &query(Some("ZBTJ"), Some("34L"), None));
        assert_eq!(found, vec![records[0].clone()]);
        // 16 for 16L and 16R, 34 for both
        assert_eq!(resolve_procedures(&records, &query(None, Some("16"), None)).len(), 1);
        assert_eq!(resolve_procedures(&records, &query(None, Some("34"), None)).len(), 2);
        // a runway nobody publishes
        assert!(resolve_procedures(&records, &query(None, Some("07"), None)).is_empty());
        // the transition after the SID, BOTPU once
        let joined = resolve_procedures(&records, &query(None, Some("34L"), Some("AAA")));
        assert_eq!(joined.len(), 1);
        let fixes: Vec<_> = joined[0].legs.iter().map(|l| l.fix.clone().unwrap()).collect();
        assert_eq!(fixes, ["TJ896", "BOTPU", "AAA"]);
        assert_eq!(joined[0].legs[2].sequence, 3);
        assert_eq!(joined[0].transition.as_deref(), Some("AAA"));
        assert_eq!(joined[0].runways, ["34L"]);

        // a source without runways (EUROCONTROL): kept for any runway
        let mut unknown = records[0].clone();
        unknown.runways = vec![];
        assert_eq!(resolve_procedures(&[unknown], &query(None, Some("27R"), None)).len(), 1);

        // a STAR: the transition before
        let star = procedure(STAR, &["34L"], None, &["BOTPU", "TJ896"]);
        let transition = procedure(STAR, &[], Some("AAA"), &["AAA", "BOTPU"]);
        let fixes: Vec<_> = star
            .join(&transition)
            .legs
            .iter()
            .map(|l| l.fix.clone().unwrap())
            .collect();
        assert_eq!(fixes, ["AAA", "BOTPU", "TJ896"]);
        assert_eq!(star.label(), "BOTPU3T (STAR ZBTJ RWY 34L)");
    }
}
