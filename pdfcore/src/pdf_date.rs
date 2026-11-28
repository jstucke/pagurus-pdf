//! Writing dates as PDF dates (ISO 32000-1 §7.9.4), as attached files and comments carry them.

use std::time::{SystemTime, UNIX_EPOCH};

/// `time` as a PDF date in the time zone `utc_offset_minutes` ahead of UTC:
/// `D:YYYYMMDDHHmmSSZ` in UTC itself, else `D:YYYYMMDDHHmmSS+HH'mm'` (or `-`). An offset of a day
/// or more, which no time zone has and a PDF date can't write, counts as UTC. None if the date
/// there falls before 1970 or after 9999.
pub(crate) fn pdf_date(time: SystemTime, utc_offset_minutes: i32) -> Option<String> {
    let utc_offset_minutes = if utc_offset_minutes.unsigned_abs() < 24 * 60 { utc_offset_minutes } else { 0 };
    let secs = i64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let local = secs.checked_add(i64::from(utc_offset_minutes) * 60)?;
    if local < 0 {
        return None;
    }
    let (days, rest) = (local / 86_400, local % 86_400);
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
    if year > 9999 {
        return None;
    }
    let (h, m, s) = (rest / 3600, rest % 3600 / 60, rest % 60);
    let zone = match utc_offset_minutes {
        0 => "Z".to_string(),
        o => {
            let (sign, o) = if o < 0 { ('-', -o) } else { ('+', o) };
            format!("{sign}{:02}'{:02}'", o / 60, o % 60)
        }
    };
    Some(format!("D:{year:04}{month:02}{day:02}{h:02}{m:02}{s:02}{zone}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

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
}
