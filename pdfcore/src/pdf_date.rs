//! Writing dates as PDF dates (ISO 32000-1 §7.9.4), as attached files and comments carry them,
//! reading them as moments, as signatures need them, and showing a moment as a clock does.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::LocalTime;

/// A date and time of day, as the clocks of a time zone show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockTime {
    pub year: i64,
    /// 1 to 12.
    pub month: u8,
    /// 1 to 31.
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl LocalTime {
    /// What its time zone's clocks showed at its moment. An offset of a day or more, which no
    /// time zone has, counts as UTC.
    pub fn clock(&self) -> ClockTime {
        let secs = match self.time.duration_since(UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
            // A part of a second before a whole one is still in the second before it.
            Err(e) => {
                let d = e.duration();
                let secs = d.as_secs().saturating_add(u64::from(d.subsec_nanos() != 0));
                i64::try_from(secs).map_or(i64::MIN, |s| -s)
            }
        };
        clock_at(secs.saturating_add(i64::from(real_offset(self.utc_offset_minutes)) * 60))
    }
}

/// `utc_offset_minutes`, or 0 if it's a day or more, which no time zone is.
fn real_offset(utc_offset_minutes: i32) -> i32 {
    if utc_offset_minutes.unsigned_abs() < 24 * 60 { utc_offset_minutes } else { 0 }
}

/// The sign, hours and minutes of an offset of `utc_offset_minutes` from UTC, as a time zone is
/// written; one of a day or more counts as none.
pub(crate) fn offset_parts(utc_offset_minutes: i32) -> (char, i32, i32) {
    let o = real_offset(utc_offset_minutes);
    (if o < 0 { '-' } else { '+' }, o.abs() / 60, o.abs() % 60)
}

/// The date and time of day `secs` seconds after 1970-01-01 00:00 (before it if negative).
fn clock_at(secs: i64) -> ClockTime {
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Days since 1970-01-01 to a civil date (Howard Hinnant's `civil_from_days`).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    // Each fits: a day is 1 to 31, a month 1 to 12, the rest of the day under 86 400 seconds.
    let small = |n: i64| n as u8;
    ClockTime {
        year,
        month: small(month),
        day: small(day),
        hour: small(rest / 3600),
        minute: small(rest % 3600 / 60),
        second: small(rest % 60),
    }
}

/// `time` as a PDF date in the time zone `utc_offset_minutes` ahead of UTC:
/// `D:YYYYMMDDHHmmSSZ` in UTC itself, else `D:YYYYMMDDHHmmSS+HH'mm'` (or `-`). An offset of a day
/// or more, which no time zone has and a PDF date can't write, counts as UTC. None if the date
/// there falls before 1970 or after 9999.
pub(crate) fn pdf_date(time: SystemTime, utc_offset_minutes: i32) -> Option<String> {
    let utc_offset_minutes = real_offset(utc_offset_minutes);
    let secs = i64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let local = secs.checked_add(i64::from(utc_offset_minutes) * 60)?;
    if local < 0 {
        return None;
    }
    let ClockTime { year, month, day, hour, minute, second } = clock_at(local);
    if year > 9999 {
        return None;
    }
    let zone = match utc_offset_minutes {
        0 => "Z".to_string(),
        o => {
            let (sign, hours, minutes) = offset_parts(o);
            format!("{sign}{hours:02}'{minutes:02}'")
        }
    };
    Some(format!("D:{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}{zone}"))
}

/// The moment the PDF date `s` (`D:YYYYMMDDHHmmSSOHH'mm'`, every part after the year optional,
/// the `D:` too) names, in the time zone it's written in (UTC if it names none). None if it isn't
/// one, or falls before 1970.
pub(crate) fn parse_moment(s: &str) -> Option<LocalTime> {
    let s = s.trim();
    let s = s.strip_prefix("D:").unwrap_or(s);
    let (digits, zone) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    if digits.len() < 4 || digits.len() % 2 != 0 || digits.len() > 14 {
        return None;
    }
    let part = |i: usize, default: i64| digits.get(4 + 2 * i..6 + 2 * i).map_or(Some(default), |d| d.parse().ok());
    let year: i64 = digits[..4].parse().ok()?;
    let (month, day, h, m, sec) = (part(0, 1)?, part(1, 1)?, part(2, 0)?, part(3, 0)?, part(4, 0)?);
    let valid = (1..=12).contains(&month) && (1..=31).contains(&day) && h < 24 && m < 60 && sec < 60;
    let utc_offset_minutes = zone_offset(zone)?;
    if !valid {
        return None;
    }
    // Days since 1970-01-01 of a civil date (Howard Hinnant's `days_from_civil`).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + h * 3600 + m * 60 + sec - i64::from(utc_offset_minutes) * 60;
    let time = UNIX_EPOCH + Duration::from_secs(u64::try_from(secs).ok()?);
    Some(LocalTime { time, utc_offset_minutes })
}

/// The minutes ahead of UTC a PDF date's time zone `zone` (`Z`, `+HH'mm'`, `-HH'mm`, `+HH` or
/// nothing) says; None if it isn't one.
fn zone_offset(zone: &str) -> Option<i32> {
    let Some(sign) = zone.chars().next() else { return Some(0) };
    let rest = &zone[sign.len_utf8()..];
    match sign {
        'Z' if rest.trim_matches(|c: char| c.is_ascii_digit() || c == '\'').is_empty() => Some(0),
        '+' | '-' => {
            let digits: String = rest.chars().filter(|c| *c != '\'').collect();
            if !digits.chars().all(|c| c.is_ascii_digit()) || !matches!(digits.len(), 2 | 4) {
                return None;
            }
            let h: i32 = digits[..2].parse().ok()?;
            let m: i32 = if digits.len() == 4 { digits[2..].parse().ok()? } else { 0 };
            if h > 23 || m > 59 {
                return None;
            }
            let minutes = h * 60 + m;
            Some(if sign == '-' { -minutes } else { minutes })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_dates_are_utc_civil_dates() {
        let at = |secs| pdf_date(UNIX_EPOCH + Duration::from_secs(secs), 0);
        assert_eq!(at(0).as_deref(), Some("D:19700101000000Z"));
        assert_eq!(at(1_794_834_180).as_deref(), Some("D:20261116130300Z"));
        assert_eq!(at(951_782_400).as_deref(), Some("D:20000229000000Z"), "a leap day");
        assert_eq!(pdf_date(UNIX_EPOCH - Duration::from_secs(1), 0), None);
        assert_eq!(at(253_402_300_799).as_deref(), Some("D:99991231235959Z"));
        assert_eq!(at(253_402_300_800), None, "a year of five digits isn't a PDF date");
    }

    #[test]
    fn a_local_date_is_the_civil_date_there_with_its_offset() {
        let at = |secs, offset| pdf_date(UNIX_EPOCH + Duration::from_secs(secs), offset);
        assert_eq!(at(1_794_834_180, 60).as_deref(), Some("D:20261116140300+01'00'"));
        assert_eq!(at(1_794_834_180, -330).as_deref(), Some("D:20261116073300-05'30'"));
        assert_eq!(at(1_794_834_180, 11 * 60).as_deref(), Some("D:20261117000300+11'00'"), "the next day there");
        assert_eq!(at(0, -60), None, "1969 there");
        assert_eq!(at(1_794_834_180, 24 * 60).as_deref(), Some("D:20261116130300Z"), "no such zone: UTC");
        assert_eq!(at(1_794_834_180, i32::MIN).as_deref(), Some("D:20261116130300Z"));
    }

    #[test]
    fn a_local_time_reads_as_its_zones_clocks_showed_it() {
        let clock = |secs: i64, utc_offset_minutes| {
            let time = if secs < 0 {
                UNIX_EPOCH - Duration::from_secs(secs.unsigned_abs())
            } else {
                UNIX_EPOCH + Duration::from_secs(secs as u64)
            };
            let c = LocalTime { time, utc_offset_minutes }.clock();
            (c.year, c.month, c.day, c.hour, c.minute, c.second)
        };
        assert_eq!(clock(1_794_834_185, 0), (2026, 11, 16, 13, 3, 5));
        assert_eq!(clock(1_794_834_180, 11 * 60), (2026, 11, 17, 0, 3, 0), "the next day there");
        assert_eq!(clock(1_794_834_180, -330), (2026, 11, 16, 7, 33, 0));
        assert_eq!(clock(951_782_400, 0), (2000, 2, 29, 0, 0, 0), "a leap day");
        assert_eq!(clock(-1, 0), (1969, 12, 31, 23, 59, 59), "before 1970");
        let just_before = LocalTime { time: UNIX_EPOCH - Duration::from_millis(500), utc_offset_minutes: 0 }.clock();
        assert_eq!((just_before.year, just_before.second), (1969, 59), "half a second before 1970");
        assert_eq!(clock(0, -60), (1969, 12, 31, 23, 0, 0));
        assert_eq!(clock(1_794_834_180, 24 * 60), (2026, 11, 16, 13, 3, 0), "no such zone: UTC");
    }

    #[test]
    fn pdf_dates_read_back_as_the_moment_they_name() {
        let at =
            |s| parse_moment(s).map(|t| (t.time.duration_since(UNIX_EPOCH).unwrap().as_secs(), t.utc_offset_minutes));
        assert_eq!(at("D:20261116130300Z"), Some((1_794_834_180, 0)));
        assert_eq!(at("D:20261116140300+01'00'"), Some((1_794_834_180, 60)));
        assert_eq!(at("D:20261116073300-05'30"), Some((1_794_834_180, -330)), "no closing apostrophe");
        assert_eq!(at("20261116130300"), Some((1_794_834_180, 0)), "no zone, no D:");
        assert_eq!(at("D:20261116140300+01"), Some((1_794_834_180, 60)), "hours only");
        assert_eq!(at("D:20000229"), Some((951_782_400, 0)), "a leap day, no time");
        assert_eq!(at("D:2026"), Some((1_767_225_600, 0)), "the year alone");
        for bad in [
            "D:20261316",
            "D:202611161303001",
            "D:20261116130300+25'00'",
            "D:19691231",
            "nonsense",
            "D:2026x",
            "D:2026é",
            "D:2026+é",
        ] {
            assert_eq!(at(bad), None, "{bad}");
        }
    }
}
