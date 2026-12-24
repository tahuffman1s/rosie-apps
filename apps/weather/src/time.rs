//! Civil-date math and time formatting for the place's wall clock (no dependencies).
//! Everything here works on [`LocalDateTime`] / [`LocalDate`]: the place's own local time.

use crate::model::{LocalDate, LocalDateTime};

/// 2024-01-01T00:00:00Z. A device clock before this was never set (no RTC battery), so TLS
/// certificate checks would fail.
pub const SANE_UNIX: i64 = 1_704_067_200;

/// Whether the device clock looks set (not the 1970 default).
pub fn clock_is_set(unix: i64) -> bool {
    unix >= SANE_UNIX
}

/// Days since 1970-01-01 for a proleptic Gregorian date.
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

/// Whether `y` is a Gregorian leap year.
pub fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// Days in month `m` (1..=12) of year `y`; 0 for an invalid month.
pub fn days_in_month(y: i32, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Parse `n` ASCII digits at `s[at..at + n]`.
fn digits(s: &[u8], at: usize, n: usize) -> Option<u32> {
    let part = s.get(at..at + n)?;
    if !part.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(part.iter().fold(0u32, |a, b| a * 10 + u32::from(b - b'0')))
}

/// Parse "YYYY-MM-DD"; rejects anything else, including impossible dates.
pub fn parse_date(s: &str) -> Option<LocalDate> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let year = digits(b, 0, 4)? as i32;
    let month = digits(b, 5, 2)? as u8;
    let day = digits(b, 8, 2)? as u8;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some(LocalDate { year, month, day })
}

/// Parse "YYYY-MM-DDTHH:MM"; rejects anything else.
pub fn parse_datetime(s: &str) -> Option<LocalDateTime> {
    let b = s.as_bytes();
    if b.len() != 16 || b[10] != b'T' || b[13] != b':' {
        return None;
    }
    let date = parse_date(s.get(..10)?)?;
    let hour = digits(b, 11, 2)? as u8;
    let minute = digits(b, 14, 2)? as u8;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some(LocalDateTime {
        year: date.year,
        month: date.month,
        day: date.day,
        hour,
        minute,
    })
}

/// Days since the epoch of a date.
fn epoch_days(d: LocalDate) -> i64 {
    days_from_civil(i64::from(d.year), i64::from(d.month), i64::from(d.day))
}

/// A date from days since the epoch.
fn date_from_epoch_days(z: i64) -> LocalDate {
    let (y, m, d) = civil_from_days(z);
    LocalDate {
        year: y as i32,
        month: m as u8,
        day: d as u8,
    }
}

/// Weekday of a date, 0 = Monday .. 6 = Sunday.
pub fn weekday(d: LocalDate) -> u8 {
    (epoch_days(d) + 3).rem_euclid(7) as u8
}

/// "Mon".."Sun" for a weekday index (wraps).
pub fn weekday_short(index: u8) -> &'static str {
    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][usize::from(index % 7)]
}

/// "Jan".."Dec" for a month 1..=12 ("?" otherwise).
pub fn month_short(month: u8) -> &'static str {
    const N: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    month
        .checked_sub(1)
        .and_then(|i| N.get(usize::from(i)))
        .copied()
        .unwrap_or("?")
}

/// The date `n` days after `d` (negative goes back).
pub fn add_days(d: LocalDate, n: i64) -> LocalDate {
    date_from_epoch_days(epoch_days(d) + n)
}

/// The calendar date of a date-time.
pub fn date_of(t: LocalDateTime) -> LocalDate {
    LocalDate {
        year: t.year,
        month: t.month,
        day: t.day,
    }
}

/// The place's wall clock right now, from the device's unix time and the place's UTC offset.
pub fn place_now(device_unix: i64, utc_offset_s: i32) -> LocalDateTime {
    let local = device_unix + i64::from(utc_offset_s);
    let date = date_from_epoch_days(local.div_euclid(86_400));
    let secs = local.rem_euclid(86_400);
    LocalDateTime {
        year: date.year,
        month: date.month,
        day: date.day,
        hour: (secs / 3600) as u8,
        minute: (secs % 3600 / 60) as u8,
    }
}

/// Hour on a 12-hour clock (1..=12) and its "AM"/"PM".
fn twelve(hour: u8) -> (u8, &'static str) {
    let h = match hour % 12 {
        0 => 12,
        h => h,
    };
    (h, if hour % 24 < 12 { "AM" } else { "PM" })
}

/// "14:00" on a 24-hour clock; "2 PM" (whole hours) or "2:30 PM" on a 12-hour clock.
pub fn fmt_time(t: LocalDateTime, h24: bool) -> String {
    if h24 {
        return format!("{:02}:{:02}", t.hour, t.minute);
    }
    let (h, ap) = twelve(t.hour);
    if t.minute == 0 {
        format!("{h} {ap}")
    } else {
        format!("{h}:{:02} {ap}", t.minute)
    }
}

/// A short hour label for chart axes: "14" or "2p" ("12a" is midnight).
pub fn fmt_hour_short(t: LocalDateTime, h24: bool) -> String {
    if h24 {
        return format!("{:02}", t.hour);
    }
    let (h, ap) = twelve(t.hour);
    format!("{h}{}", if ap == "AM" { 'a' } else { 'p' })
}

/// "Thu 10 Dec" for a date.
pub fn fmt_date(d: LocalDate) -> String {
    format!(
        "{} {} {}",
        weekday_short(weekday(d)),
        d.day,
        month_short(d.month)
    )
}

/// How long ago something was: "just now", "5 min ago", "3 h ago", "2 days ago".
pub fn fmt_age(secs: i64) -> String {
    if secs < 90 {
        "just now".into()
    } else if secs < 3600 {
        format!("{} min ago", secs / 60)
    } else if secs < 86_400 {
        format!("{} h ago", secs / 3600)
    } else if secs < 2 * 86_400 {
        "1 day ago".into()
    } else {
        format!("{} days ago", secs / 86_400)
    }
}
