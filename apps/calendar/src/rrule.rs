//! RRULE model, parsing, serialization and per-period candidate generation.
//!
//! Supported: FREQ=DAILY|WEEKLY|MONTHLY|YEARLY, INTERVAL, COUNT, UNTIL, BYDAY (with
//! ordinals for MONTHLY/YEARLY), BYMONTHDAY (negative allowed), BYMONTH, BYSETPOS, WKST.
//! Other parts are preserved in `unknown`. BYWEEKNO and BYYEARDAY make the rule
//! "unsupported" (`supported()` is false): the event then shows only its first
//! instance. BYHOUR/BYMINUTE/BYSECOND are kept and ignored. FREQ=HOURLY and finer do
//! not parse at all (the whole RRULE is preserved as an unknown property).
//!
//! YEARLY semantics (RFC 5545 3.3.10): with BYMONTH the BYDAY ordinals count inside
//! each month; BYMONTHDAY without BYMONTH applies to every month; BYDAY without
//! BYMONTH and BYMONTHDAY ranges over the whole year (ordinals count in the year).

use crate::civil::{days_in_month, ym_add, Date, Ndt, Weekday};
use crate::error::{Error, Result};
use crate::event::When;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rrule {
    pub freq: Freq,
    pub interval: u32,
    pub count: Option<u32>,
    pub until: Option<When>,
    /// (ordinal, weekday); ordinal None = every such weekday.
    pub byday: Vec<(Option<i8>, Weekday)>,
    pub bymonthday: Vec<i8>,
    pub bymonth: Vec<u8>,
    /// Positions (1-based, negative from the end) selected from each period's set.
    pub bysetpos: Vec<i16>,
    pub wkst: Weekday,
    /// Unsupported parts, kept for round trip.
    pub unknown: Vec<(String, String)>,
}

impl Rrule {
    pub fn new(freq: Freq) -> Rrule {
        Rrule {
            freq,
            interval: 1,
            count: None,
            until: None,
            byday: vec![],
            bymonthday: vec![],
            bymonth: vec![],
            bysetpos: vec![],
            wkst: Weekday::Mon,
            unknown: vec![],
        }
    }

    pub fn parse(s: &str) -> Result<Rrule> {
        let bad = |m: &str| Error::Parse(format!("RRULE '{s}': {m}"));
        let mut r = Rrule::new(Freq::Daily);
        let mut have_freq = false;
        for part in s.split(';').filter(|p| !p.is_empty()) {
            let (k, v) = part.split_once('=').ok_or_else(|| bad("missing '='"))?;
            let k = k.to_ascii_uppercase();
            match k.as_str() {
                "FREQ" => {
                    r.freq = match v.to_ascii_uppercase().as_str() {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => return Err(bad("unsupported FREQ")),
                    };
                    have_freq = true;
                }
                "INTERVAL" => {
                    r.interval = v
                        .parse()
                        .ok()
                        .filter(|n| *n >= 1)
                        .ok_or_else(|| bad("INTERVAL"))?
                }
                "COUNT" => r.count = Some(v.parse().map_err(|_| bad("COUNT"))?),
                "UNTIL" => {
                    r.until = Some(if v.len() == 8 {
                        When::Date(Date::parse_ical(v)?)
                    } else {
                        let (t, utc) = Ndt::parse_ical(v)?;
                        if utc {
                            When::Utc(t)
                        } else {
                            When::Floating(t)
                        }
                    })
                }
                "BYDAY" => {
                    for d in v.split(',') {
                        let d = d.trim();
                        if d.len() < 2 {
                            return Err(bad("BYDAY"));
                        }
                        let (num, wd) = d.split_at(d.len() - 2);
                        let wd = Weekday::from_ical(wd).ok_or_else(|| bad("BYDAY weekday"))?;
                        let n = if num.is_empty() {
                            None
                        } else {
                            let n: i8 = num.parse().map_err(|_| bad("BYDAY ordinal"))?;
                            if n == 0 || n.abs() > 53 {
                                return Err(bad("BYDAY ordinal"));
                            }
                            Some(n)
                        };
                        r.byday.push((n, wd));
                    }
                }
                "BYMONTHDAY" => {
                    for d in v.split(',') {
                        let n: i8 = d.parse().map_err(|_| bad("BYMONTHDAY"))?;
                        if n == 0 || n.abs() > 31 {
                            return Err(bad("BYMONTHDAY"));
                        }
                        r.bymonthday.push(n);
                    }
                }
                "BYMONTH" => {
                    for d in v.split(',') {
                        let n: u8 = d.parse().map_err(|_| bad("BYMONTH"))?;
                        if !(1..=12).contains(&n) {
                            return Err(bad("BYMONTH"));
                        }
                        r.bymonth.push(n);
                    }
                }
                "BYSETPOS" => {
                    for d in v.split(',') {
                        let n: i16 = d.trim().parse().map_err(|_| bad("BYSETPOS"))?;
                        if n == 0 || n.abs() > 366 {
                            return Err(bad("BYSETPOS"));
                        }
                        r.bysetpos.push(n);
                    }
                }
                "WKST" => r.wkst = Weekday::from_ical(v).ok_or_else(|| bad("WKST"))?,
                _ => r.unknown.push((k, v.to_string())),
            }
        }
        if !have_freq {
            return Err(bad("no FREQ"));
        }
        Ok(r)
    }

    pub fn to_value(&self) -> String {
        let mut p = vec![format!(
            "FREQ={}",
            match self.freq {
                Freq::Daily => "DAILY",
                Freq::Weekly => "WEEKLY",
                Freq::Monthly => "MONTHLY",
                Freq::Yearly => "YEARLY",
            }
        )];
        if self.interval != 1 {
            p.push(format!("INTERVAL={}", self.interval));
        }
        if let Some(c) = self.count {
            p.push(format!("COUNT={c}"));
        }
        match &self.until {
            Some(When::Date(d)) => p.push(format!("UNTIL={}", d.to_ical())),
            Some(When::Utc(t)) => p.push(format!("UNTIL={}Z", t.to_ical())),
            Some(When::Floating(t)) | Some(When::Zoned(t, _)) => {
                p.push(format!("UNTIL={}", t.to_ical()))
            }
            None => {}
        }
        if !self.byday.is_empty() {
            let v: Vec<String> = self
                .byday
                .iter()
                .map(|(n, w)| {
                    format!(
                        "{}{}",
                        n.map(|n| n.to_string()).unwrap_or_default(),
                        w.ical()
                    )
                })
                .collect();
            p.push(format!("BYDAY={}", v.join(",")));
        }
        if !self.bymonthday.is_empty() {
            let v: Vec<String> = self.bymonthday.iter().map(|n| n.to_string()).collect();
            p.push(format!("BYMONTHDAY={}", v.join(",")));
        }
        if !self.bymonth.is_empty() {
            let v: Vec<String> = self.bymonth.iter().map(|n| n.to_string()).collect();
            p.push(format!("BYMONTH={}", v.join(",")));
        }
        if !self.bysetpos.is_empty() {
            let v: Vec<String> = self.bysetpos.iter().map(|n| n.to_string()).collect();
            p.push(format!("BYSETPOS={}", v.join(",")));
        }
        if self.wkst != Weekday::Mon {
            p.push(format!("WKST={}", self.wkst.ical()));
        }
        for (k, v) in &self.unknown {
            p.push(format!("{k}={v}"));
        }
        p.join(";")
    }

    /// False when the rule uses parts this engine cannot expand (BYWEEKNO,
    /// BYYEARDAY): the event is then shown once, at DTSTART.
    pub fn supported(&self) -> bool {
        !self
            .unknown
            .iter()
            .any(|(k, _)| k == "BYWEEKNO" || k == "BYYEARDAY")
    }

    fn month_ok(&self, m: u8) -> bool {
        self.bymonth.is_empty() || self.bymonth.contains(&m)
    }

    fn weekday_ok(&self, d: Date) -> bool {
        self.byday.is_empty() || self.byday.iter().any(|(_, w)| *w == d.weekday())
    }

    fn monthday_ok(&self, d: Date) -> bool {
        self.bymonthday.is_empty()
            || self
                .bymonthday
                .iter()
                .any(|n| resolve_monthday(*n, d.year, d.month) == Some(d.day))
    }

    /// Dates of period `k` (0 = the period containing `start`), sorted.
    /// Dates before `start` may be returned; the caller filters them.
    pub fn period_dates(&self, start: Date, k: i64) -> Vec<Date> {
        let v = self.period_candidates(start, k);
        if self.bysetpos.is_empty() {
            return v;
        }
        let n = v.len() as i64;
        let mut out: Vec<Date> = self
            .bysetpos
            .iter()
            .filter_map(|p| {
                let i = if *p > 0 { *p as i64 - 1 } else { n + *p as i64 };
                (0..n).contains(&i).then(|| v[i as usize])
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    fn period_candidates(&self, start: Date, k: i64) -> Vec<Date> {
        let step = k * self.interval as i64;
        match self.freq {
            Freq::Daily => {
                let d = start.add_days(step);
                if self.month_ok(d.month) && self.weekday_ok(d) && self.monthday_ok(d) {
                    vec![d]
                } else {
                    vec![]
                }
            }
            Freq::Weekly => {
                let back = (start.weekday().index() - self.wkst.index()).rem_euclid(7);
                let base = start.add_days(-back + step * 7);
                let mut v: Vec<Date> = if self.byday.is_empty() {
                    vec![base.add_days((start.weekday().index() - self.wkst.index()).rem_euclid(7))]
                } else {
                    self.byday
                        .iter()
                        .map(|(_, w)| base.add_days((w.index() - self.wkst.index()).rem_euclid(7)))
                        .collect()
                };
                v.retain(|d| self.month_ok(d.month) && self.monthday_ok(*d));
                v.sort();
                v.dedup();
                v
            }
            Freq::Monthly => {
                let (y, m) = ym_add(start.year, start.month, step);
                if !self.month_ok(m) {
                    return vec![];
                }
                self.month_dates(y, m, start.day)
            }
            Freq::Yearly => {
                let y = start.year + step as i32;
                let mut v: Vec<Date> = if !self.bymonth.is_empty() {
                    self.bymonth
                        .iter()
                        .flat_map(|m| self.month_dates(y, *m, start.day))
                        .collect()
                } else if !self.bymonthday.is_empty() {
                    (1..=12u8)
                        .flat_map(|m| self.month_dates(y, m, start.day))
                        .collect()
                } else if !self.byday.is_empty() {
                    self.year_byday_dates(y)
                } else {
                    self.month_dates(y, start.month, start.day)
                };
                v.sort();
                v.dedup();
                v
            }
        }
    }

    /// BYDAY over a whole year (YEARLY without BYMONTH/BYMONTHDAY); ordinals count
    /// within the year.
    fn year_byday_dates(&self, y: i32) -> Vec<Date> {
        let first = Date::ymd(y, 1, 1);
        let days = if crate::civil::is_leap(y) { 366 } else { 365 };
        let mut v = Vec::new();
        for (ord, wd) in &self.byday {
            let all: Vec<Date> = (0..days)
                .map(|i| first.add_days(i))
                .filter(|d| d.weekday() == *wd)
                .collect();
            pick_nth(&all, *ord, &mut v);
        }
        v.retain(|d| self.month_ok(d.month));
        v
    }

    fn month_dates(&self, y: i32, m: u8, default_day: u8) -> Vec<Date> {
        let n = days_in_month(y, m);
        let mut v: Vec<Date> = Vec::new();
        if !self.bymonthday.is_empty() {
            for md in &self.bymonthday {
                if let Some(d) = resolve_monthday(*md, y, m) {
                    v.push(Date {
                        year: y,
                        month: m,
                        day: d,
                    });
                }
            }
            if !self.byday.is_empty() {
                v.retain(|d| self.weekday_ok(*d));
            }
        } else if !self.byday.is_empty() {
            for (ord, wd) in &self.byday {
                let all: Vec<Date> = (1..=n)
                    .map(|d| Date {
                        year: y,
                        month: m,
                        day: d,
                    })
                    .filter(|d| d.weekday() == *wd)
                    .collect();
                pick_nth(&all, *ord, &mut v);
            }
        } else if default_day <= n {
            v.push(Date {
                year: y,
                month: m,
                day: default_day,
            });
        }
        v.sort();
        v.dedup();
        v
    }

    /// Index of a period safely at or before the one containing `target`.
    pub fn period_floor(&self, start: Date, target: Date) -> i64 {
        if target <= start {
            return 0;
        }
        let iv = self.interval as i64;
        let n = match self.freq {
            Freq::Daily => (target.days() - start.days()) / iv,
            Freq::Weekly => {
                let back = (start.weekday().index() - self.wkst.index()).rem_euclid(7);
                (target.days() - (start.days() - back)) / 7 / iv
            }
            Freq::Monthly => {
                ((target.year as i64 * 12 + target.month as i64)
                    - (start.year as i64 * 12 + start.month as i64))
                    / iv
            }
            Freq::Yearly => (target.year - start.year) as i64 / iv,
        };
        (n - 1).max(0)
    }
}

/// Push the `ord`-th (1-based; negative from the end; None = all) entry of `all`.
fn pick_nth(all: &[Date], ord: Option<i8>, out: &mut Vec<Date>) {
    match ord {
        None => out.extend_from_slice(all),
        Some(o) if o > 0 => out.extend(all.get(o as usize - 1).copied()),
        Some(o) => {
            let i = all.len() as i64 + o as i64;
            if i >= 0 {
                out.extend(all.get(i as usize).copied());
            }
        }
    }
}

fn resolve_monthday(n: i8, y: i32, m: u8) -> Option<u8> {
    let len = days_in_month(y, m) as i8;
    let d = if n > 0 { n } else { len + n + 1 };
    (1..=len).contains(&d).then_some(d as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_serialize() {
        let s = "FREQ=MONTHLY;INTERVAL=2;COUNT=5;BYDAY=-1FR,MO;BYMONTH=1,2;WKST=SU;X-FOO=bar";
        let r = Rrule::parse(s).unwrap();
        assert_eq!(r.freq, Freq::Monthly);
        assert_eq!(
            r.byday,
            vec![(Some(-1), Weekday::Fri), (None, Weekday::Mon)]
        );
        assert_eq!(r.unknown, vec![("X-FOO".into(), "bar".into())]);
        assert_eq!(Rrule::parse(&r.to_value()).unwrap(), r);
        let u = Rrule::parse("FREQ=DAILY;UNTIL=20261231T235959Z").unwrap();
        assert!(matches!(u.until, Some(When::Utc(_))));
        assert_eq!(u.to_value(), "FREQ=DAILY;UNTIL=20261231T235959Z");
    }

    #[test]
    fn parse_errors() {
        assert!(Rrule::parse("INTERVAL=2").is_err());
        assert!(Rrule::parse("FREQ=HOURLY").is_err());
        assert!(Rrule::parse("FREQ=DAILY;INTERVAL=0").is_err());
        assert!(Rrule::parse("FREQ=WEEKLY;BYDAY=XX").is_err());
        assert!(Rrule::parse("FREQ=MONTHLY;BYMONTHDAY=0").is_err());
    }

    #[test]
    fn monthly_last_friday_and_negative_day() {
        let mut r = Rrule::new(Freq::Monthly);
        r.byday = vec![(Some(-1), Weekday::Fri)];
        let s = Date::ymd(2026, 1, 1);
        assert_eq!(r.period_dates(s, 0), vec![Date::ymd(2026, 1, 30)]);
        assert_eq!(r.period_dates(s, 1), vec![Date::ymd(2026, 2, 27)]);
        let mut r = Rrule::new(Freq::Monthly);
        r.bymonthday = vec![-1];
        assert_eq!(r.period_dates(s, 1), vec![Date::ymd(2026, 2, 28)]);
    }

    #[test]
    fn monthly_31_skips_short_months() {
        let r = Rrule::new(Freq::Monthly);
        let s = Date::ymd(2026, 1, 31);
        assert_eq!(r.period_dates(s, 1), vec![]);
        assert_eq!(r.period_dates(s, 2), vec![Date::ymd(2026, 3, 31)]);
    }

    #[test]
    fn weekly_byday_wkst() {
        let mut r = Rrule::new(Freq::Weekly);
        r.byday = vec![(None, Weekday::Sun), (None, Weekday::Mon)];
        let s = Date::ymd(2026, 12, 9); // Wednesday
        assert_eq!(
            r.period_dates(s, 0),
            vec![Date::ymd(2026, 12, 7), Date::ymd(2026, 12, 13)]
        );
        r.wkst = Weekday::Sun;
        assert_eq!(
            r.period_dates(s, 0),
            vec![Date::ymd(2026, 12, 6), Date::ymd(2026, 12, 7)]
        );
    }

    #[test]
    fn yearly_leap_day() {
        let r = Rrule::new(Freq::Yearly);
        let s = Date::ymd(2024, 2, 29);
        assert_eq!(r.period_dates(s, 1), vec![]);
        assert_eq!(r.period_dates(s, 4), vec![Date::ymd(2028, 2, 29)]);
    }
}
