use crate::error::ThrustError;
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};

const AIRAC_EPOCH: (i32, u32, u32) = (1998, 1, 29);

pub fn airac_code_from_date(date: NaiveDate) -> String {
    let epoch = airac_epoch();
    let delta_days = (date - epoch).num_days();
    let serial = delta_days.div_euclid(28);
    let effective = epoch + Duration::days(serial * 28);
    let ordinal = (effective.ordinal0() / 28) + 1;
    format!("{:02}{:02}", effective.year() % 100, ordinal)
}

pub fn airac_year_epoch(year: i32) -> Result<NaiveDate, ThrustError> {
    let beg = NaiveDate::from_ymd_opt(year, 1, 1).ok_or_else(|| ThrustError::ParseError("Invalid year".to_string()))?;
    let extra_days = (beg - airac_epoch()).num_days().rem_euclid(28);
    Ok(beg - Duration::days(extra_days - 28))
}

pub fn effective_date_from_airac_code(airac_code: &str) -> Result<NaiveDate, ThrustError> {
    let (year, cycle) = parse_airac_code(airac_code)?;
    let year_epoch = airac_year_epoch(year)?;
    let effective = year_epoch + Duration::days((cycle as i64 - 1) * 28);

    if airac_code_from_date(effective) != airac_code {
        return Err(ThrustError::ParseError(format!(
            "AIRAC mismatch for calculated start date: {effective}"
        )));
    }
    Ok(effective)
}

pub fn airac_interval(airac_code: &str) -> Result<(NaiveDate, NaiveDate), ThrustError> {
    let begin = effective_date_from_airac_code(airac_code)?;
    Ok((begin, begin + Duration::days(28)))
}

fn parse_airac_code(airac_code: &str) -> Result<(i32, u32), ThrustError> {
    if airac_code.len() != 4 || !airac_code.chars().all(|c| c.is_ascii_digit()) {
        return Err(ThrustError::ParseError(
            "AIRAC code must be in YYCC format, e.g. 2508".to_string(),
        ));
    }

    let yy = airac_code[0..2]
        .parse::<i32>()
        .map_err(|e| ThrustError::ParseError(e.to_string()))?;
    let cc = airac_code[2..4]
        .parse::<u32>()
        .map_err(|e| ThrustError::ParseError(e.to_string()))?;
    if !(1..=14).contains(&cc) {
        return Err(ThrustError::ParseError(
            "AIRAC cycle number must be between 01 and 14".to_string(),
        ));
    }

    Ok((2000 + yy, cc))
}

/// The entry in effect at `when`, among entries sorted by effective time
/// (then version): the latest one effective at or before `when`, its
/// latest version; without `when`, the latest one. Before them all, the
/// earliest one, with `in_effect` false. `None` only without entries.
///
/// With [`set_closest_cycle`], an edition more than a cycle old may give way
/// to the following one, closer in time (`in_effect` false then).
///
/// This is the one rule to choose an edition of a collection of files
/// (AIRAC cycles of EUROCONTROL, archives of China, exports of the SIA,
/// NASR subscriptions, editions of aiploader).
pub fn select<T>(
    entries: &[T],
    when: Option<DateTime<Utc>>,
    effective: impl Fn(&T) -> Option<DateTime<Utc>>,
) -> Option<Selected<'_, T>> {
    select_with(entries, when, effective, closest_cycle())
}

/// [`select`], with the closest rule or not.
pub fn select_with<T>(
    entries: &[T],
    when: Option<DateTime<Utc>>,
    effective: impl Fn(&T) -> Option<DateTime<Utc>>,
    closest: bool,
) -> Option<Selected<'_, T>> {
    let Some(when) = when else {
        return entries.last().map(|entry| Selected { entry, in_effect: true });
    };
    let before = entries.iter().rposition(|e| effective(e).is_some_and(|t| t <= when));
    if closest {
        // An entry effective for more than a cycle may have been replaced
        // by one missing here: the next one, if closer to `when` than the
        // end of the cycle of this one.
        let cycle = chrono::Duration::days(28);
        // its latest version
        let start = before.map_or(0, |i| i + 1);
        let after = entries[start..]
            .iter()
            .position(|e| effective(e).is_some_and(|t| t > when))
            .map(|i| {
                let t = effective(&entries[start + i]);
                let same = entries[start + i..].iter().take_while(|e| effective(e) == t).count();
                &entries[start + i + same - 1]
            });
        let late = before
            .and_then(|i| effective(&entries[i]))
            .map(|t| when - (t + cycle))
            .filter(|late| *late > chrono::Duration::zero());
        if let (Some(late), Some(entry)) = (late, after) {
            if effective(entry).is_some_and(|t| t - when < late) {
                return Some(Selected {
                    entry,
                    in_effect: false,
                });
            }
        }
    }
    match before {
        Some(i) => Some(Selected {
            entry: &entries[i],
            in_effect: true,
        }),
        None => entries.first().map(|entry| Selected {
            entry,
            in_effect: false,
        }),
    }
}

static CLOSEST_CYCLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether [`select`] may choose the edition following the one in effect,
/// when that one is more than a cycle (28 days) old and the following one
/// closer in time: an edition missing in between (AIRAC 2611 missing on 15
/// November 2026: 2612, from 26 November, rather than 2606). Off by default.
/// For the whole process.
pub fn set_closest_cycle(closest: bool) {
    CLOSEST_CYCLE.store(closest, std::sync::atomic::Ordering::Relaxed);
}

/// See [`set_closest_cycle`].
pub fn closest_cycle() -> bool {
    CLOSEST_CYCLE.load(std::sync::atomic::Ordering::Relaxed)
}

/// An entry chosen by [`select`].
#[derive(Debug, Clone, Copy)]
pub struct Selected<'a, T> {
    pub entry: &'a T,
    /// Whether it is in effect at the date asked for (false: the earliest
    /// entry, all of them being later)
    pub in_effect: bool,
}

/// The start of a day, in UTC.
pub fn day_start(date: NaiveDate) -> DateTime<Utc> {
    date.and_hms_opt(0, 0, 0).expect("midnight").and_utc()
}

fn airac_epoch() -> NaiveDate {
    NaiveDate::from_ymd_opt(AIRAC_EPOCH.0, AIRAC_EPOCH.1, AIRAC_EPOCH.2).expect("Invalid AIRAC epoch")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_code_and_date_consistency() {
        let date = NaiveDate::from_ymd_opt(2025, 8, 15).expect("valid date");
        let code = airac_code_from_date(date);
        assert_eq!(code.len(), 4);

        let effective = effective_date_from_airac_code(&code).expect("valid effective date");
        assert!(effective <= date);
        assert!(date < effective + Duration::days(28));

        let (begin, end) = airac_interval(&code).expect("valid interval");
        assert_eq!(begin, effective);
        assert_eq!(end, begin + Duration::days(28));
    }

    #[test]
    fn select_in_effect() {
        let day = |d| day_start(NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap());
        let entries = ["2026-10-29", "2026-11-26", "2026-11-26"];
        let pick = |when: Option<DateTime<Utc>>| {
            let s = select(&entries, when, |e| Some(day(e))).unwrap();
            entries.iter().position(|e| std::ptr::eq(e, s.entry)).unwrap()
        };
        assert_eq!(pick(None), 2);
        assert_eq!(pick(Some(day("2026-12-01"))), 2); // the latest version
        assert_eq!(pick(Some(day("2026-11-01"))), 0);
        let before = select(&entries, Some(day("2025-01-01")), |e| Some(day(e))).unwrap();
        assert!(!before.in_effect);
        assert!(select::<&str>(&[], None, |_| None).is_none());
    }

    #[test]
    fn select_closest() {
        let day = |d| day_start(NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap());
        // 2611 (2026-10-29) missing
        let entries = ["2026-06-11", "2026-11-26", "2026-11-26", "2026-12-24"];
        let pick = |when: &'static str, closest: bool| {
            let s = select_with(&entries, Some(day(when)), |e| Some(day(e)), closest).unwrap();
            (
                entries.iter().position(|e| std::ptr::eq(e, s.entry)).unwrap(),
                s.in_effect,
            )
        };
        assert_eq!(pick("2026-11-15", false), (0, true));
        assert_eq!(pick("2026-11-15", true), (2, false)); // 2612, its latest version
        assert_eq!(pick("2026-06-20", true), (0, true)); // within its cycle
        assert_eq!(pick("2026-07-20", true), (0, true)); // closer to its end
        assert_eq!(pick("2026-12-01", true), (2, true));
    }

    #[test]
    fn rejects_invalid_airac_codes() {
        assert!(effective_date_from_airac_code("ABCD").is_err());
        assert!(effective_date_from_airac_code("2515").is_err());
        assert!(effective_date_from_airac_code("250").is_err());
    }
}
