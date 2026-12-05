//! Clock helpers: Unix seconds to and from the UTC text forms the feeds and pages use.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Parses `2026-12-03T22:39:41Z`, `2026-12-03T22:39:41+00:00`, `2026-12-03 22:39` and a bare
/// Unix-seconds number.
pub fn parse(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(ts) = s.parse::<i64>() {
        return Some(ts);
    }
    let b = s.as_bytes();
    if b.len() < 16 || b[4] != b'-' || b[7] != b'-' || b[13] != b':' {
        return None;
    }
    let n = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d, h, mi) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?);
    let (sec, mut rest) = if b.get(16) == Some(&b':') { (n(17, 19)?, &s[19..]) } else { (0, &s[16..]) };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days_in_month = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&mo) || !(1..=days_in_month[(mo - 1) as usize]).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    if let Some(stripped) = rest.strip_prefix('.') {
        rest = stripped.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let offset = match rest.as_bytes().first() {
        None | Some(b'Z') => 0,
        Some(sign @ (b'+' | b'-')) => {
            let hh: i64 = rest.get(1..3)?.parse().ok()?;
            let mm: i64 = rest.get(4..6).and_then(|m| m.parse().ok()).unwrap_or(0);
            (hh * 3600 + mm * 60) * if *sign == b'+' { 1 } else { -1 }
        }
        _ => return None,
    };
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec - offset)
}

/// The UTC day of `ts`: `2026-12-03`.
pub fn day(ts: i64) -> String {
    let (y, m, d) = civil_from_days(ts.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

/// `2026-12-03 22:39 UTC`
pub fn fmt_utc(ts: i64) -> String {
    let (y, m, d) = civil_from_days(ts.div_euclid(86_400));
    let s = ts.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", s / 3600, s % 3600 / 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_instants_round_trip() {
        // 1796273880 is the posted_ts recorded beside "2026-12-03T04:58:00Z" in fixtures/.
        assert_eq!(parse("2026-12-03T04:58:00Z"), Some(1_796_273_880));
        assert_eq!(parse("2026-12-03T11:58:00+07:00"), Some(1_796_273_880));
        assert_eq!(parse("2026-12-03 04:58"), Some(1_796_273_880));
        assert_eq!(parse("1796273880"), Some(1_796_273_880));
        assert_eq!(fmt_utc(1_796_273_880), "2026-12-03 04:58 UTC");
        assert_eq!(fmt_utc(951_782_400), "2000-02-29 00:00 UTC");
        assert_eq!(day(1_796_273_880), "2026-12-03");
        assert_eq!(day(1_796_342_399), "2026-12-03");
        assert_eq!(day(1_796_342_400), "2026-12-04");
        assert_eq!(parse("yesterday"), None);
        assert_eq!(parse("2026-13-45 99:99"), None);
        assert_eq!(parse("2026-02-29 10:00"), None);
        assert_eq!(parse("2028-02-29 10:00").map(fmt_utc).as_deref(), Some("2028-02-29 10:00 UTC"));
    }
}
