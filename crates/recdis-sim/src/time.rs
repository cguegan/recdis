//! UTC time without a calendar library: seconds since 1970 and back.

/// Seconds since 1970-01-01T00:00:00Z from `YYYY-MM-DDTHH:MM:SSZ`.
pub fn parse_utc(s: &str) -> Option<i64> {
    let s = s.strip_suffix('Z')?;
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-').map(str::parse::<i64>);
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let mut t = time.split(':').map(str::parse::<i64>);
    let (hh, mm, ss) = (t.next()?.ok()?, t.next()?.ok()?, t.next()?.ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    Some(days_from_civil(y, m, day) * 86_400 + hh * 3600 + mm * 60 + ss)
}

// Howard Hinnant's algorithms for the proleptic Gregorian calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Calendar date and time of day.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Utc {
    /// Year.
    pub year: i64,
    /// Month, 1 to 12.
    pub month: u32,
    /// Day, 1 to 31.
    pub day: u32,
    /// Hour.
    pub hour: u32,
    /// Minute.
    pub minute: u32,
    /// Seconds with fraction.
    pub second: f64,
}

/// Splits seconds since 1970 into a date and time.
pub fn to_utc(t: f64) -> Utc {
    let days = (t / 86_400.0).floor();
    let secs = t - days * 86_400.0;
    #[allow(clippy::cast_possible_truncation)]
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Utc {
        year: y,
        month: m as u32,
        day: d as u32,
        hour: (secs / 3600.0) as u32,
        minute: ((secs % 3600.0) / 60.0) as u32,
        second: secs % 60.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let t = parse_utc("2026-06-01T12:34:56Z").expect("valid");
        assert_eq!(t, 1_780_317_296);
        let u = to_utc(t as f64 + 0.25);
        assert_eq!(
            (u.year, u.month, u.day, u.hour, u.minute),
            (2026, 6, 1, 12, 34)
        );
        assert!((u.second - 56.25).abs() < 1e-9);
        assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0));
        let leap = to_utc(parse_utc("2028-02-29T23:59:59Z").expect("leap day") as f64);
        assert_eq!((leap.month, leap.day), (2, 29));
        assert_eq!(parse_utc("2026-13-01T00:00:00Z"), None);
        assert_eq!(parse_utc("2026-06-01 12:00:00"), None);
    }
}
