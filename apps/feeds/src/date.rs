//! Dates in feeds (RFC 822 and RFC 3339, loosely) to unix time, and unix time to short text.

/// 2024-01-01T00:00:00Z. A device clock before this was never set, so TLS would fail.
pub const SANE_UNIX: i64 = 1_704_067_200;

/// Whether the device clock looks set.
pub fn clock_is_set(unix: i64) -> bool {
    unix >= SANE_UNIX
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Inverse of [`days_from_civil`]: (year, month, day).
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn month_by_name(s: &str) -> Option<i64> {
    let s = s.get(..3)?;
    MONTHS
        .iter()
        .position(|m| m.eq_ignore_ascii_case(s))
        .map(|i| i as i64 + 1)
}

fn unix_of(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64, offset_s: i64) -> Option<i64> {
    if !(1..=12).contains(&mo)
        || !(1..=31).contains(&d)
        || h > 24
        || mi > 59
        || s > 60
        || !(1000..=9999).contains(&y)
    {
        return None;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + s - offset_s)
}

/// A zone as seconds east of UTC: `Z`, `GMT`, `+0100`, `-05:00`, US zone names. Unknown
/// names count as UTC.
fn zone(s: &str) -> i64 {
    let s = s.trim();
    if let Some(sign) = s.chars().next().filter(|c| *c == '+' || *c == '-') {
        let digits: String = s[1..].chars().filter(char::is_ascii_digit).collect();
        let (h, m) = match digits.len() {
            1 | 2 => (digits.parse::<i64>().unwrap_or(0), 0),
            3 => (
                digits[..1].parse().unwrap_or(0),
                digits[1..].parse().unwrap_or(0),
            ),
            n if n >= 4 => (
                digits[..2].parse().unwrap_or(0),
                digits[2..4].parse().unwrap_or(0),
            ),
            _ => (0, 0),
        };
        let v = h * 3600 + m * 60;
        return if sign == '-' { -v } else { v };
    }
    match s.to_ascii_uppercase().as_str() {
        "EST" => -5 * 3600,
        "EDT" => -4 * 3600,
        "CST" => -6 * 3600,
        "CDT" => -5 * 3600,
        "MST" => -7 * 3600,
        "MDT" => -6 * 3600,
        "PST" => -8 * 3600,
        "PDT" => -7 * 3600,
        "CET" => 3600,
        "CEST" => 7200,
        "BST" => 3600,
        _ => 0,
    }
}

/// `HH:MM[:SS[.fff]]` to (h, m, s).
fn clock(s: &str) -> Option<(i64, i64, i64)> {
    let mut it = s.split(':');
    let h = it.next()?.trim().parse().ok()?;
    let m = it.next()?.trim().parse().ok()?;
    let sec = match it.next() {
        Some(x) => x.split(['.', ',']).next()?.trim().parse().ok()?,
        None => 0,
    };
    Some((h, m, sec))
}

/// RFC 822 / 2822 as feeds write it: `Fri, 11 Dec 2026 22:26:57 GMT`, weekday optional,
/// two-digit years, seconds optional, zone optional.
fn rfc822(s: &str) -> Option<i64> {
    let s = s.rsplit_once(',').map_or(s, |(_, r)| r);
    let mut w = s.split_whitespace();
    let d: i64 = w.next()?.parse().ok()?;
    let mo = month_by_name(w.next()?)?;
    let mut y: i64 = w.next()?.parse().ok()?;
    if y < 70 {
        y += 2000;
    } else if y < 100 {
        y += 1900;
    }
    let (h, mi, sec) = w.next().and_then(clock).unwrap_or((0, 0, 0));
    let off = w.next().map_or(0, zone);
    unix_of(y, mo, d, h, mi, sec, off)
}

/// RFC 3339 / ISO 8601: `2026-12-02T20:51:19+00:00`, `2026-12-02 20:51Z`, `2026-12-02`.
fn rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y: i64 = s.get(..4)?.parse().ok()?;
    let mo: i64 = s.get(5..7)?.parse().ok()?;
    let d: i64 = s.get(8..10)?.parse().ok()?;
    let rest = s.get(10..)?.trim_start_matches(['T', 't', ' ']);
    if rest.is_empty() {
        return unix_of(y, mo, d, 0, 0, 0, 0);
    }
    let zone_at = rest.find(['Z', 'z', '+']).or_else(|| rest.rfind('-'));
    let (time, z) = match zone_at {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let (h, mi, sec) = clock(time)?;
    unix_of(y, mo, d, h, mi, sec, zone(z))
}

/// Parse a date from a feed; None when it is in neither format.
pub fn parse(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    rfc3339(s).or_else(|| rfc822(s))
}

/// "just now", "5 min ago", "3 h ago", "2 d ago", then the date ("11 Dec", with the year
/// when it is not this year). `offset_s` is local time minus UTC.
pub fn fmt_age(then: i64, now: i64, offset_s: i64) -> String {
    let age = now - then;
    match age {
        i64::MIN..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", age / 60),
        3600..=86_399 => format!("{} h ago", age / 3600),
        86_400..=604_799 => format!("{} d ago", age / 86_400),
        _ => fmt_date(then, now, offset_s),
    }
}

/// "11 Dec", or "11 Dec 2025" when `then` is not in the year of `now`.
pub fn fmt_date(then: i64, now: i64, offset_s: i64) -> String {
    let (y, m, d) = civil_from_days((then + offset_s).div_euclid(86_400));
    let (ny, _, _) = civil_from_days((now + offset_s).div_euclid(86_400));
    let mon = MONTHS[(m - 1).clamp(0, 11) as usize];
    if y == ny {
        format!("{d} {mon}")
    } else {
        format!("{d} {mon} {y}")
    }
}

/// Local (hour, minute) of a unix time.
pub fn hour_minute(unix: i64, offset_s: i64) -> (u8, u8) {
    let s = (unix + offset_s).rem_euclid(86_400);
    ((s / 3600) as u8, (s % 3600 / 60) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_797_028_017; // 2026-12-11T22:26:57Z

    #[test]
    fn rfc822_forms() {
        assert_eq!(parse("Fri, 11 Dec 2026 22:26:57 GMT"), Some(T));
        assert_eq!(parse("Fri, 11 Dec 2026 22:26:57 UTC"), Some(T));
        assert_eq!(parse("11 Dec 2026 22:26:57 +0000"), Some(T));
        assert_eq!(parse("Fri, 11 Dec 2026 23:26:57 +0100"), Some(T));
        assert_eq!(parse("Fri, 11 Dec 2026 17:26:57 EST"), Some(T));
        assert_eq!(parse("Fri, 11 Dec 26 22:26:57 Z"), Some(T));
        assert_eq!(parse("Friday, 11 December 2026 22:26 GMT"), Some(T - 57));
        assert_eq!(parse("11 Dec 2026"), Some(T - 22 * 3600 - 26 * 60 - 57));
    }

    #[test]
    fn rfc3339_forms() {
        assert_eq!(parse("2026-12-11T22:26:57Z"), Some(T));
        assert_eq!(parse("2026-12-11T22:26:57+00:00"), Some(T));
        assert_eq!(parse("2026-12-11T17:26:57-05:00"), Some(T));
        assert_eq!(parse("2026-12-11T22:26:57.123456Z"), Some(T));
        assert_eq!(parse("2026-12-11 22:26:57"), Some(T));
        assert_eq!(parse("2026-12-12T03:56:57+0530"), Some(T));
        assert_eq!(parse("2026-12-11"), Some(T - 22 * 3600 - 26 * 60 - 57));
        assert_eq!(parse("  2026-12-11T22:26Z "), Some(T - 57));
    }

    #[test]
    fn nonsense_is_none() {
        for s in [
            "",
            "yesterday",
            "2026-13-01",
            "32 Dec 2026 10:00:00 GMT",
            "Fri, 11 Foo 2026",
            "0000-00-00",
            "2026-12-11T99:00:00Z",
        ] {
            assert_eq!(parse(s), None, "{s}");
        }
    }

    #[test]
    fn ages_and_dates() {
        assert_eq!(fmt_age(T, T + 30, 0), "just now");
        assert_eq!(fmt_age(T + 500, T, 0), "just now");
        assert_eq!(fmt_age(T, T + 300, 0), "5 min ago");
        assert_eq!(fmt_age(T, T + 3 * 3600 + 5, 0), "3 h ago");
        assert_eq!(fmt_age(T, T + 2 * 86_400, 0), "2 d ago");
        assert_eq!(fmt_age(T, T + 8 * 86_400, 0), "11 Dec");
        assert_eq!(fmt_age(T, T + 30 * 86_400, 0), "11 Dec 2026");
        assert_eq!(fmt_date(T, T, 3 * 3600), "12 Dec");
        assert_eq!(hour_minute(T, 0), (22, 26));
        assert_eq!(hour_minute(T, -5 * 3600), (17, 26));
        assert!(clock_is_set(T) && !clock_is_set(0));
    }
}
