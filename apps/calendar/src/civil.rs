//! Hand-rolled proleptic Gregorian date math (no dependencies).
//!
//! `Ndt` is a "naive" date-time: seconds since 1970-01-01T00:00:00 with no zone
//! attached. Whether it means UTC or local wall time is up to the context; the
//! public docs of each API say which.

use crate::error::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Weekday {
    Mon = 0,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    pub const ALL: [Weekday; 7] = [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
        Weekday::Sun,
    ];
    pub fn index(self) -> i64 {
        self as i64
    }
    pub fn from_index(i: i64) -> Weekday {
        Weekday::ALL[i.rem_euclid(7) as usize]
    }
    pub fn ical(self) -> &'static str {
        ["MO", "TU", "WE", "TH", "FR", "SA", "SU"][self as usize]
    }
    pub fn from_ical(s: &str) -> Option<Weekday> {
        let i = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
            .iter()
            .position(|x| x.eq_ignore_ascii_case(s))?;
        Some(Weekday::ALL[i])
    }
    pub fn short_name(self) -> &'static str {
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][self as usize]
    }
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_month(y: i32, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
    }
}

/// Add `n` months to a (year, month) pair.
pub fn ym_add(y: i32, m: u8, n: i64) -> (i32, u8) {
    let t = y as i64 * 12 + (m as i64 - 1) + n;
    (t.div_euclid(12) as i32, (t.rem_euclid(12) + 1) as u8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl Date {
    pub fn new(year: i32, month: u8, day: u8) -> Option<Date> {
        if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
            return None;
        }
        Some(Date { year, month, day })
    }
    /// Panics on an invalid date; for literals in tests and constants.
    pub fn ymd(year: i32, month: u8, day: u8) -> Date {
        Date::new(year, month, day).expect("invalid date")
    }
    /// Days since 1970-01-01.
    pub fn days(self) -> i64 {
        days_from_civil(self.year as i64, self.month as i64, self.day as i64)
    }
    pub fn from_days(z: i64) -> Date {
        let (y, m, d) = civil_from_days(z);
        Date {
            year: y as i32,
            month: m as u8,
            day: d as u8,
        }
    }
    pub fn weekday(self) -> Weekday {
        Weekday::from_index(self.days() + 3)
    }
    pub fn add_days(self, n: i64) -> Date {
        Date::from_days(self.days() + n)
    }
    pub fn days_in_month(self) -> u8 {
        days_in_month(self.year, self.month)
    }
    /// Add months, clamping the day to the target month's length.
    pub fn add_months(self, n: i64) -> Date {
        let (y, m) = ym_add(self.year, self.month, n);
        Date {
            year: y,
            month: m,
            day: self.day.min(days_in_month(y, m)),
        }
    }
    pub fn midnight(self) -> Ndt {
        Ndt(self.days() * 86400)
    }
    /// `YYYYMMDD`
    pub fn to_ical(self) -> String {
        format!("{:04}{:02}{:02}", self.year, self.month, self.day)
    }
    pub fn parse_ical(s: &str) -> Result<Date> {
        let b = s.as_bytes();
        if b.len() != 8 || !b.iter().all(u8::is_ascii_digit) {
            return Err(Error::Parse(format!("bad DATE '{s}'")));
        }
        let y: i32 = s[0..4].parse().unwrap();
        let m: u8 = s[4..6].parse().unwrap();
        let d: u8 = s[6..8].parse().unwrap();
        Date::new(y, m, d).ok_or_else(|| Error::Parse(format!("bad DATE '{s}'")))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ndt(pub i64);

impl Ndt {
    pub fn from_parts(d: Date, h: u32, m: u32, s: u32) -> Ndt {
        Ndt(d.days() * 86400 + (h * 3600 + m * 60 + s) as i64)
    }
    pub fn date(self) -> Date {
        Date::from_days(self.0.div_euclid(86400))
    }
    pub fn secs_of_day(self) -> i64 {
        self.0.rem_euclid(86400)
    }
    /// (hour, minute, second)
    pub fn hms(self) -> (u32, u32, u32) {
        let s = self.secs_of_day();
        ((s / 3600) as u32, (s % 3600 / 60) as u32, (s % 60) as u32)
    }
    pub fn add_secs(self, s: i64) -> Ndt {
        Ndt(self.0 + s)
    }
    /// Shift by a UTC offset (UTC -> local).
    pub fn shift(self, offset_secs: i32) -> Ndt {
        Ndt(self.0 + offset_secs as i64)
    }
    /// `YYYYMMDDTHHMMSS` (no `Z`).
    pub fn to_ical(self) -> String {
        let (h, m, s) = self.hms();
        format!("{}T{:02}{:02}{:02}", self.date().to_ical(), h, m, s)
    }
    /// Parses `YYYYMMDDTHHMMSS` with an optional trailing `Z`; returns (value, is_utc).
    pub fn parse_ical(s: &str) -> Result<(Ndt, bool)> {
        let bad = || Error::Parse(format!("bad DATE-TIME '{s}'"));
        let (body, utc) = match s.strip_suffix(['Z', 'z']) {
            Some(b) => (b, true),
            None => (s, false),
        };
        let b = body.as_bytes();
        if b.len() != 15 || b[8] != b'T' && b[8] != b't' {
            return Err(bad());
        }
        let d = Date::parse_ical(&body[0..8]).map_err(|_| bad())?;
        let t = &body[9..];
        if !t.bytes().all(|c| c.is_ascii_digit()) {
            return Err(bad());
        }
        let h: u32 = t[0..2].parse().unwrap();
        let m: u32 = t[2..4].parse().unwrap();
        let sec: u32 = t[4..6].parse().unwrap();
        if h > 23 || m > 59 || sec > 60 {
            return Err(bad());
        }
        Ok((Ndt::from_parts(d, h, m, sec.min(59)), utc))
    }
    /// Unix seconds (UTC) -> naive UTC.
    pub fn from_unix(secs: i64) -> Ndt {
        Ndt(secs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_and_weekdays() {
        assert_eq!(Date::ymd(1970, 1, 1).days(), 0);
        assert_eq!(Date::ymd(1970, 1, 1).weekday(), Weekday::Thu);
        assert_eq!(Date::ymd(2026, 12, 9).weekday(), Weekday::Wed);
        assert_eq!(Date::ymd(2000, 2, 29).weekday(), Weekday::Tue);
        assert_eq!(Date::ymd(1969, 12, 31).days(), -1);
    }

    #[test]
    fn roundtrip_days() {
        for z in (-800_000..800_000).step_by(997) {
            assert_eq!(Date::from_days(z).days(), z);
        }
    }

    #[test]
    fn leap_and_month_len() {
        assert!(is_leap(2000) && !is_leap(1900) && is_leap(2024) && !is_leap(2026));
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert!(Date::new(2026, 2, 29).is_none());
    }

    #[test]
    fn add_months_clamps() {
        assert_eq!(Date::ymd(2026, 1, 31).add_months(1), Date::ymd(2026, 2, 28));
        assert_eq!(
            Date::ymd(2026, 12, 15).add_months(2),
            Date::ymd(2027, 2, 15)
        );
        assert_eq!(
            Date::ymd(2026, 1, 15).add_months(-2),
            Date::ymd(2025, 11, 15)
        );
        assert_eq!(ym_add(2026, 1, -1), (2025, 12));
    }

    #[test]
    fn ndt_parse_format() {
        let (t, utc) = Ndt::parse_ical("20261209T093005Z").unwrap();
        assert!(utc);
        assert_eq!(t.date(), Date::ymd(2026, 12, 9));
        assert_eq!(t.hms(), (9, 30, 5));
        assert_eq!(t.to_ical(), "20261209T093005");
        assert!(Ndt::parse_ical("20261209").is_err());
        assert!(Ndt::parse_ical("20261309T000000").is_err());
        assert!(Date::parse_ical("2026120").is_err());
    }

    #[test]
    fn negative_ndt() {
        let t = Ndt(-1);
        assert_eq!(t.date(), Date::ymd(1969, 12, 31));
        assert_eq!(t.hms(), (23, 59, 59));
    }
}
