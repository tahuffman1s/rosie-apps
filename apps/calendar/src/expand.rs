//! Occurrence expansion: turns events (with RRULE, EXDATE and RECURRENCE-ID
//! overrides) into concrete occurrences in local wall time.

use crate::civil::{Date, Ndt};
use crate::event::{Event, When};
use crate::rrule::Rrule;
use std::collections::BTreeMap;

/// Safety cap on candidate periods walked for one rule.
const MAX_PERIODS: i64 = 200_000;

/// One concrete instance of an event. All times are local wall time; for all-day
/// events `start` is local midnight and `end` is the (exclusive) end midnight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occurrence {
    pub uid: String,
    pub summary: String,
    pub location: String,
    pub start: Ndt,
    pub end: Ndt,
    pub all_day: bool,
    pub recurring: bool,
    /// Original start of this instance in the master's series.
    pub recurrence_start: Ndt,
}

impl Occurrence {
    /// Overlaps the half-open local range [rs, re). Zero-length events count when
    /// their start lies in the range.
    pub fn overlaps(&self, rs: Ndt, re: Ndt) -> bool {
        overlaps(self.start, self.end, rs, re)
    }
    /// Occurs on the given local day.
    pub fn covers(&self, day: Date) -> bool {
        self.overlaps(day.midnight(), day.add_days(1).midnight())
    }
    /// For all-day events: last day covered (inclusive).
    pub fn last_day(&self) -> Date {
        if self.end > self.start {
            self.end.add_secs(-1).date()
        } else {
            self.start.date()
        }
    }
}

fn overlaps(s: Ndt, e: Ndt, rs: Ndt, re: Ndt) -> bool {
    if e <= s {
        s >= rs && s < re
    } else {
        s < re && e > rs
    }
}

fn make_occ(ev: &Event, start: Ndt, off: i32, recurring: bool, rec_start: Ndt) -> Occurrence {
    Occurrence {
        uid: ev.uid.clone(),
        summary: ev.summary.clone(),
        location: ev.location.clone(),
        start,
        end: start.add_secs(ev.span_secs(off)),
        all_day: ev.is_all_day(),
        recurring,
        recurrence_start: rec_start,
    }
}

fn when_matches(w: &When, local_start: Ndt, off: i32) -> bool {
    match w {
        When::Date(d) => *d == local_start.date(),
        _ => w.to_local(off) == local_start,
    }
}

/// Expand one master event over the local range [rs, re). Overrides are
/// RECURRENCE-ID instances belonging to the same UID.
pub fn expand_event(master: &Event, overrides: &[&Event], rs: Ndt, re: Ndt, off: i32) -> Vec<Occurrence> {
    expand_with_source(master, overrides, rs, re, off).into_iter().map(|(o, _)| o).collect()
}

/// Like `expand_event`, with the index of the event that supplied each
/// occurrence: 0 = master, i+1 = overrides[i].
pub fn expand_with_source(master: &Event, overrides: &[&Event], rs: Ndt, re: Ndt, off: i32) -> Vec<(Occurrence, usize)> {
    let mut out = Vec::new();
    let dtstart = master.start.to_local(off);
    let is_override_target = |t: Ndt| {
        overrides
            .iter()
            .any(|o| o.recurrence_id.as_ref().is_some_and(|r| when_matches(r, t, off)))
    };
    match &master.rrule {
        None => {
            let o = make_occ(master, dtstart, off, false, dtstart);
            if o.overlaps(rs, re) && !is_override_target(dtstart) {
                out.push((o, 0));
            }
        }
        Some(rule) => expand_rule(master, rule, rs, re, off, &mut |start| {
            if master.exdates.iter().any(|x| when_matches(x, start, off)) || is_override_target(start) {
                return;
            }
            let o = make_occ(master, start, off, true, start);
            if o.overlaps(rs, re) {
                out.push((o, 0));
            }
        }),
    }
    for (i, ov) in overrides.iter().enumerate() {
        let st = ov.start.to_local(off);
        let rec_start = ov.recurrence_id.as_ref().map(|r| r.to_local(off)).unwrap_or(st);
        let o = make_occ(ov, st, off, true, rec_start);
        if o.overlaps(rs, re) {
            out.push((o, i + 1));
        }
    }
    out.sort_by(|a, b| (a.0.start, &a.0.uid).cmp(&(b.0.start, &b.0.uid)));
    out
}

/// Walk the rule, calling `emit(start)` for every generated instance
/// (COUNT/UNTIL applied; EXDATE not) until past `re`.
fn expand_rule(master: &Event, rule: &Rrule, rs: Ndt, re: Ndt, off: i32, emit: &mut dyn FnMut(Ndt)) {
    let dtstart = master.start.to_local(off);
    let start_date = dtstart.date();
    let tod = dtstart.secs_of_day();
    let until: Option<(Ndt, bool)> = rule.until.as_ref().map(|u| (u.to_local(off), u.is_date()));
    let mut k = 0i64;
    if rule.count.is_none() {
        let span_days = master.span_secs(off) / 86400 + 1;
        k = rule.period_floor(start_date, rs.date().add_days(-span_days - 1));
    }
    let mut n = 0u32;
    let end_k = k + MAX_PERIODS;
    while k < end_k {
        for d in rule.period_dates(start_date, k) {
            if d < start_date {
                continue;
            }
            let st = Ndt(d.days() * 86400 + tod);
            if let Some((u, date_only)) = until {
                if (date_only && d > u.date()) || (!date_only && st > u) {
                    return;
                }
            }
            n += 1;
            if let Some(c) = rule.count {
                if n > c {
                    return;
                }
            }
            if st >= re {
                return;
            }
            emit(st);
        }
        k += 1;
    }
}

/// Expand every event over the local range [rs, re), grouping RECURRENCE-ID
/// overrides with their master by UID. Sorted by start.
pub fn expand_all(events: &[Event], rs: Ndt, re: Ndt, off: i32) -> Vec<Occurrence> {
    expand_all_with_events(events, rs, re, off).into_iter().map(|(o, _)| o).collect()
}

/// Same, but also yields the event each occurrence came from.
pub fn expand_all_with_events(events: &[Event], rs: Ndt, re: Ndt, off: i32) -> Vec<(Occurrence, &Event)> {
    let mut groups: BTreeMap<&str, (Option<&Event>, Vec<&Event>)> = BTreeMap::new();
    let mut orphans: Vec<&Event> = Vec::new();
    for e in events {
        let g = groups.entry(e.uid.as_str()).or_default();
        if e.recurrence_id.is_some() {
            g.1.push(e);
        } else if g.0.is_none() {
            g.0 = Some(e);
        } else {
            orphans.push(e); // duplicate UID without RECURRENCE-ID
        }
    }
    let mut out: Vec<(Occurrence, &Event)> = Vec::new();
    for (_, (master, ovs)) in groups {
        match master {
            Some(m) => {
                for (o, src) in expand_with_source(m, &ovs, rs, re, off) {
                    out.push((o, if src == 0 { m } else { ovs[src - 1] }));
                }
            }
            None => orphans.extend(ovs),
        }
    }
    for e in orphans {
        for (o, _) in expand_with_source(e, &[], rs, re, off) {
            out.push((o, e));
        }
    }
    out.sort_by(|a, b| (a.0.start, &a.0.uid).cmp(&(b.0.start, &b.0.uid)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::civil::Weekday;
    use crate::rrule::Freq;

    fn dt(y: i32, m: u8, d: u8, h: u32, mi: u32) -> Ndt {
        Ndt::from_parts(Date::ymd(y, m, d), h, mi, 0)
    }
    fn ev(uid: &str, start: When, end: Option<When>) -> Event {
        let mut e = Event::new(uid, start, end);
        e.uid = uid.into();
        e
    }
    fn starts(v: &[Occurrence]) -> Vec<Date> {
        v.iter().map(|o| o.start.date()).collect()
    }
    fn range(a: Date, b: Date) -> (Ndt, Ndt) {
        (a.midnight(), b.midnight())
    }

    #[test]
    fn single_event_range() {
        let e = ev("a", When::Floating(dt(2026, 12, 9, 10, 0)), Some(When::Floating(dt(2026, 12, 9, 11, 0))));
        let (rs, re) = range(Date::ymd(2026, 12, 9), Date::ymd(2026, 12, 10));
        assert_eq!(expand_all(std::slice::from_ref(&e), rs, re, 0).len(), 1);
        let (rs, re) = range(Date::ymd(2026, 12, 10), Date::ymd(2026, 12, 11));
        assert!(expand_all(&[e], rs, re, 0).is_empty());
    }

    #[test]
    fn daily_count_and_interval() {
        let mut e = ev("a", When::Floating(dt(2026, 1, 1, 9, 0)), None);
        let mut r = Rrule::new(Freq::Daily);
        r.interval = 2;
        r.count = Some(4);
        e.rrule = Some(r);
        let (rs, re) = range(Date::ymd(2026, 1, 1), Date::ymd(2026, 2, 1));
        let o = expand_all(&[e], rs, re, 0);
        assert_eq!(starts(&o), vec![Date::ymd(2026, 1, 1), Date::ymd(2026, 1, 3), Date::ymd(2026, 1, 5), Date::ymd(2026, 1, 7)]);
    }

    #[test]
    fn weekly_byday_until_exdate() {
        let mut e = ev("a", When::Floating(dt(2026, 12, 7, 9, 0)), None); // Monday
        let mut r = Rrule::new(Freq::Weekly);
        r.byday = vec![(None, Weekday::Mon), (None, Weekday::Wed)];
        r.until = Some(When::Floating(dt(2026, 12, 16, 9, 0)));
        e.rrule = Some(r);
        e.exdates = vec![When::Floating(dt(2026, 12, 9, 9, 0))];
        let (rs, re) = range(Date::ymd(2026, 12, 1), Date::ymd(2027, 1, 31));
        let o = expand_all(&[e], rs, re, 0);
        assert_eq!(starts(&o), vec![Date::ymd(2026, 12, 7), Date::ymd(2026, 12, 14), Date::ymd(2026, 12, 16)]);
    }

    #[test]
    fn count_includes_excluded() {
        let mut e = ev("a", When::Floating(dt(2026, 1, 1, 9, 0)), None);
        let mut r = Rrule::new(Freq::Daily);
        r.count = Some(3);
        e.rrule = Some(r);
        e.exdates = vec![When::Floating(dt(2026, 1, 2, 9, 0))];
        let (rs, re) = range(Date::ymd(2026, 1, 1), Date::ymd(2026, 2, 1));
        assert_eq!(expand_all(&[e], rs, re, 0).len(), 2);
    }

    #[test]
    fn monthly_nth_weekday_and_far_range_skip() {
        let mut e = ev("a", When::Floating(dt(2020, 1, 14, 9, 0)), None); // 2nd Tuesday
        let mut r = Rrule::new(Freq::Monthly);
        r.byday = vec![(Some(2), Weekday::Tue)];
        e.rrule = Some(r);
        let (rs, re) = range(Date::ymd(2026, 12, 1), Date::ymd(2027, 1, 1));
        let o = expand_all(&[e], rs, re, 0);
        assert_eq!(starts(&o), vec![Date::ymd(2026, 12, 8)]);
    }

    #[test]
    fn yearly_birthday_all_day_and_leap() {
        let mut e = ev("b", When::Date(Date::ymd(2000, 2, 29)), None);
        e.rrule = Some(Rrule::new(Freq::Yearly));
        let (rs, re) = range(Date::ymd(2026, 1, 1), Date::ymd(2029, 1, 1));
        let o = expand_all(&[e], rs, re, 0);
        assert_eq!(starts(&o), vec![Date::ymd(2028, 2, 29)]);
        assert!(o[0].all_day);
    }

    #[test]
    fn override_replaces_instance() {
        let mut m = ev("m", When::Floating(dt(2026, 1, 1, 9, 0)), Some(When::Floating(dt(2026, 1, 1, 10, 0))));
        m.rrule = Some(Rrule::new(Freq::Daily));
        let mut o = ev("m", When::Floating(dt(2026, 1, 2, 15, 0)), Some(When::Floating(dt(2026, 1, 2, 16, 0))));
        o.recurrence_id = Some(When::Floating(dt(2026, 1, 2, 9, 0)));
        o.summary = "moved".into();
        let (rs, re) = range(Date::ymd(2026, 1, 1), Date::ymd(2026, 1, 4));
        let v = expand_all(&[m, o], rs, re, 0);
        assert_eq!(v.len(), 3);
        assert_eq!(v[1].summary, "moved");
        assert_eq!(v[1].start, dt(2026, 1, 2, 15, 0));
        assert_eq!(v[1].recurrence_start, dt(2026, 1, 2, 9, 0));
    }

    #[test]
    fn multi_day_all_day_and_utc_shift() {
        let e = ev("t", When::Date(Date::ymd(2026, 12, 24)), Some(When::Date(Date::ymd(2026, 12, 27))));
        let (rs, re) = range(Date::ymd(2026, 12, 26), Date::ymd(2026, 12, 28));
        let o = expand_all(&[e], rs, re, 0);
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].last_day(), Date::ymd(2026, 12, 26));
        assert!(o[0].covers(Date::ymd(2026, 12, 26)) && !o[0].covers(Date::ymd(2026, 12, 27)));
        // UTC 23:30 at +2h lands on the next local day
        let (t, _) = Ndt::parse_ical("20261209T233000Z").unwrap();
        let u = ev("u", When::Utc(t), None);
        let (rs, re) = range(Date::ymd(2026, 12, 10), Date::ymd(2026, 12, 11));
        assert_eq!(expand_all(&[u], rs, re, 7200).len(), 1);
    }
}
