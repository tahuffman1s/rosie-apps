//! Occurrence expansion: turns events (with RRULE, RDATE, EXDATE and RECURRENCE-ID
//! overrides) into concrete occurrences in device-local wall time.
//!
//! Recurrence is expanded in the event's own frame: wall time in its TZID (so a
//! weekly 09:00 Europe/Paris meeting stays at 09:00 Paris across DST), UTC for `Z`
//! rules, plain wall time for floating and all-day events. Every instance is then
//! converted to device-local time. EXDATE and RECURRENCE-ID match by UTC instant
//! for timed values and by date for DATE values. `STATUS:CANCELLED` masters show
//! nothing and cancelled overrides remove their instance.
//!
//! Bounds: at most `MAX_PERIODS` rule periods are walked and `MAX_INSTANCES`
//! instances emitted per event per query; rules that cannot be expanded (BYWEEKNO,
//! BYYEARDAY) show their first instance only.

use crate::civil::{Date, Ndt};
use crate::event::{Event, When};
use crate::rrule::Rrule;
use crate::tz::{Tz, Zone};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

/// Safety cap on candidate periods walked for one rule.
const MAX_PERIODS: i64 = 200_000;
/// Safety cap on instances emitted for one event in one query.
const MAX_INSTANCES: usize = 5_000;
/// Slack (seconds) when mapping a device-local range into an event's own frame:
/// larger than any zone offset difference.
const FRAME_SLACK: i64 = 2 * 86_400;

/// One concrete instance of an event. All times are device-local wall time; for
/// all-day events `start` is local midnight and `end` is the (exclusive) end midnight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occurrence {
    pub uid: String,
    pub summary: String,
    pub location: String,
    pub start: Ndt,
    pub end: Ndt,
    pub all_day: bool,
    pub recurring: bool,
    /// Original start of this instance in the master's series (device-local).
    pub recurrence_start: Ndt,
    /// The calendar the event belongs to (`Event::cal`).
    pub cal: u32,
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

/// The frame an event's wall times live in.
enum Frame {
    /// All-day dates.
    Date,
    /// Floating (or unresolvable TZID): wall time is device-local time.
    Wall,
    Utc,
    Zone(Arc<Zone>),
}

/// A resolved instance: where it falls on the device clock and how to match it.
struct Inst {
    local: Ndt,
    /// UTC instant; `None` for all-day dates.
    utc: Option<Ndt>,
    /// Frame wall date (what DATE-valued EXDATE/RECURRENCE-ID are compared to).
    date: Date,
    /// Elapsed-time durations apply (instants), not wall-clock ones.
    abs: bool,
}

impl Frame {
    fn of(w: &When, tz: &Tz) -> Frame {
        match w {
            When::Date(_) => Frame::Date,
            When::Floating(_) => Frame::Wall,
            When::Utc(_) => Frame::Utc,
            When::Zoned(_, z) => tz.zone(z).map(Frame::Zone).unwrap_or(Frame::Wall),
        }
    }

    /// The instance for a wall time in this frame.
    fn inst(&self, w: Ndt, tz: &Tz) -> Inst {
        let date = w.date();
        match self {
            Frame::Date => Inst {
                local: date.midnight(),
                utc: None,
                date,
                abs: false,
            },
            Frame::Wall => Inst {
                local: w,
                utc: Some(tz.local_to_utc(w)),
                date,
                abs: false,
            },
            Frame::Utc => Inst {
                local: tz.utc_to_local(w),
                utc: Some(w),
                date,
                abs: true,
            },
            Frame::Zone(z) => {
                let u = z.wall_to_utc(w);
                Inst {
                    local: tz.utc_to_local(u),
                    utc: Some(u),
                    date,
                    abs: true,
                }
            }
        }
    }

    fn start_wall(w: &When) -> Ndt {
        match w {
            When::Date(d) => d.midnight(),
            When::Floating(t) | When::Utc(t) | When::Zoned(t, _) => *t,
        }
    }
}

fn inst_of(w: &When, tz: &Tz) -> Inst {
    Frame::of(w, tz).inst(Frame::start_wall(w), tz)
}

fn end_of(inst: &Inst, span: i64, tz: &Tz) -> Ndt {
    match (inst.abs, inst.utc) {
        (true, Some(u)) => tz.utc_to_local(u.add_secs(span)),
        _ => inst.local.add_secs(span),
    }
}

/// Instants and dates to exclude (EXDATE) or to replace (RECURRENCE-ID).
#[derive(Default)]
struct KeySet {
    instants: HashSet<i64>,
    dates: HashSet<Date>,
}

impl KeySet {
    fn add(&mut self, w: &When, master_is_date: bool, tz: &Tz) {
        match w {
            When::Date(d) => {
                self.dates.insert(*d);
            }
            _ => {
                if let Some(u) = w.instant(tz) {
                    self.instants.insert(u.0);
                }
                if master_is_date {
                    self.dates.insert(w.to_local(tz).date());
                }
            }
        }
    }
    fn contains(&self, i: &Inst) -> bool {
        i.utc.is_some_and(|u| self.instants.contains(&u.0)) || self.dates.contains(&i.date)
    }
}

fn make_occ(ev: &Event, local: Ndt, end: Ndt, recurring: bool, rec_start: Ndt) -> Occurrence {
    Occurrence {
        uid: ev.uid.clone(),
        summary: ev.summary.clone(),
        location: ev.location.clone(),
        start: local,
        end,
        all_day: ev.is_all_day(),
        recurring,
        recurrence_start: rec_start,
        cal: ev.cal,
    }
}

/// Expand one master event over the local range [rs, re). Overrides are
/// RECURRENCE-ID instances belonging to the same UID.
pub fn expand_event(
    master: &Event,
    overrides: &[&Event],
    rs: Ndt,
    re: Ndt,
    tz: &Tz,
) -> Vec<Occurrence> {
    expand_with_source(master, overrides, rs, re, tz)
        .into_iter()
        .map(|(o, _)| o)
        .collect()
}

/// Like `expand_event`, with the index of the event that supplied each
/// occurrence: 0 = master, i+1 = overrides[i].
pub fn expand_with_source(
    master: &Event,
    overrides: &[&Event],
    rs: Ndt,
    re: Ndt,
    tz: &Tz,
) -> Vec<(Occurrence, usize)> {
    let mut out = Vec::new();
    if !master.is_cancelled() {
        expand_master(master, overrides, rs, re, tz, &mut out);
    }
    for (i, ov) in overrides.iter().enumerate() {
        if ov.is_cancelled() {
            continue;
        }
        let inst = inst_of(&ov.start, tz);
        let end = end_of(&inst, ov.span_secs(tz), tz);
        let rec_start = ov
            .recurrence_id
            .as_ref()
            .map(|r| r.to_local(tz))
            .unwrap_or(inst.local);
        let o = make_occ(ov, inst.local, end, true, rec_start);
        if o.overlaps(rs, re) {
            out.push((o, i + 1));
        }
    }
    out.sort_by(|a, b| (a.0.start, &a.0.uid).cmp(&(b.0.start, &b.0.uid)));
    out
}

fn expand_master(
    master: &Event,
    overrides: &[&Event],
    rs: Ndt,
    re: Ndt,
    tz: &Tz,
    out: &mut Vec<(Occurrence, usize)>,
) {
    let frame = Frame::of(&master.start, tz);
    let span = master.span_secs(tz);
    let rule = master.rrule.as_ref().filter(|r| r.supported());
    let recurring = master.rrule.is_some() || !master.rdates.is_empty();
    let first = frame.inst(Frame::start_wall(&master.start), tz);

    if rule.is_none() && master.rdates.is_empty() {
        // Plain event (or a rule we cannot expand): its first instance only.
        let end = end_of(&first, span, tz);
        if !overlaps(first.local, end, rs, re) {
            return;
        }
        let mut rep = KeySet::default();
        for o in overrides {
            if let Some(r) = &o.recurrence_id {
                rep.add(r, master.is_all_day(), tz);
            }
        }
        if !rep.contains(&first) {
            out.push((
                make_occ(master, first.local, end, recurring, first.local),
                0,
            ));
        }
        return;
    }

    let mut ex = KeySet::default();
    for x in &master.exdates {
        ex.add(x, master.is_all_day(), tz);
    }
    for o in overrides {
        if let Some(r) = &o.recurrence_id {
            ex.add(r, master.is_all_day(), tz);
        }
    }
    let mut seen: HashSet<(bool, i64)> = HashSet::new();
    let mut emitted = 0usize;
    let mut emit = |inst: Inst, out: &mut Vec<(Occurrence, usize)>| -> bool {
        if !master.rdates.is_empty() {
            let key = inst
                .utc
                .map(|u| (true, u.0))
                .unwrap_or((false, inst.date.days()));
            if !seen.insert(key) {
                return true;
            }
        }
        if ex.contains(&inst) {
            return true;
        }
        let end = end_of(&inst, span, tz);
        if overlaps(inst.local, end, rs, re) {
            out.push((make_occ(master, inst.local, end, true, inst.local), 0));
            emitted += 1;
        }
        emitted < MAX_INSTANCES
    };

    match rule {
        Some(rule) => {
            if !walk_rule(master, rule, &frame, span, rs, re, tz, &mut |inst| {
                emit(inst, out)
            }) {
                return;
            }
        }
        None => {
            if !emit(first, out) {
                return;
            }
        }
    }
    for r in &master.rdates {
        if !emit(inst_of(&r.when, tz), out) {
            return;
        }
    }
}

/// Is the instance still inside the rule's UNTIL?
fn within_until(until: &When, inst: &Inst, w: Ndt, tz: &Tz) -> bool {
    match until {
        When::Date(u) => inst.date <= *u,
        When::Floating(u) => w <= *u,
        _ => match (until.instant(tz), inst.utc) {
            (Some(u), Some(i)) => i <= u,
            _ => w.date() <= until.to_local(tz).date(),
        },
    }
}

/// Walk the rule, calling `emit(instance)` for every generated instance (COUNT and
/// UNTIL applied; EXDATE not) until past `re`. `emit` returns false to stop; the
/// result is false if it did.
#[allow(clippy::too_many_arguments)]
fn walk_rule(
    master: &Event,
    rule: &Rrule,
    frame: &Frame,
    span: i64,
    rs: Ndt,
    re: Ndt,
    tz: &Tz,
    emit: &mut dyn FnMut(Inst) -> bool,
) -> bool {
    let sw = Frame::start_wall(&master.start);
    let start_date = sw.date();
    let tod = sw.secs_of_day();
    let re_frame = re.add_secs(FRAME_SLACK);
    let mut k = 0i64;
    if rule.count.is_none() {
        let span_days = span / 86400 + 1;
        k = rule.period_floor(
            start_date,
            rs.add_secs(-FRAME_SLACK).date().add_days(-span_days - 1),
        );
    }
    let mut n = 0u32;
    let end_k = k + MAX_PERIODS;
    while k < end_k {
        for d in rule.period_dates(start_date, k) {
            if d < start_date {
                continue;
            }
            let w = Ndt(d.days() * 86400 + tod);
            if w >= re_frame {
                return true;
            }
            let inst = frame.inst(w, tz);
            if let Some(u) = &rule.until {
                if !within_until(u, &inst, w, tz) {
                    return true;
                }
            }
            n += 1;
            if rule.count.is_some_and(|c| n > c) {
                return true;
            }
            if !emit(inst) {
                return false;
            }
        }
        k += 1;
    }
    true
}

/// Expand every event over the local range [rs, re), grouping RECURRENCE-ID
/// overrides with their master by UID. Sorted by start.
pub fn expand_all(events: &[Event], rs: Ndt, re: Ndt, tz: &Tz) -> Vec<Occurrence> {
    expand_all_with_events(events, rs, re, tz)
        .into_iter()
        .map(|(o, _)| o)
        .collect()
}

/// Same, but also yields the event each occurrence came from.
pub fn expand_all_with_events<'a>(
    events: &'a [Event],
    rs: Ndt,
    re: Ndt,
    tz: &Tz,
) -> Vec<(Occurrence, &'a Event)> {
    let mut groups: BTreeMap<(u32, &str), (Option<&Event>, Vec<&Event>)> = BTreeMap::new();
    let mut orphans: Vec<&Event> = Vec::new();
    for e in events {
        let g = groups.entry((e.cal, e.uid.as_str())).or_default();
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
                for (o, src) in expand_with_source(m, &ovs, rs, re, tz) {
                    out.push((o, if src == 0 { m } else { ovs[src - 1] }));
                }
            }
            None => orphans.extend(ovs),
        }
    }
    for e in orphans {
        for (o, _) in expand_with_source(e, &[], rs, re, tz) {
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
        let e = ev(
            "a",
            When::Floating(dt(2026, 12, 9, 10, 0)),
            Some(When::Floating(dt(2026, 12, 9, 11, 0))),
        );
        let (rs, re) = range(Date::ymd(2026, 12, 9), Date::ymd(2026, 12, 10));
        assert_eq!(
            expand_all(std::slice::from_ref(&e), rs, re, &Tz::fixed(0)).len(),
            1
        );
        let (rs, re) = range(Date::ymd(2026, 12, 10), Date::ymd(2026, 12, 11));
        assert!(expand_all(&[e], rs, re, &Tz::fixed(0)).is_empty());
    }

    #[test]
    fn daily_count_and_interval() {
        let mut e = ev("a", When::Floating(dt(2026, 1, 1, 9, 0)), None);
        let mut r = Rrule::new(Freq::Daily);
        r.interval = 2;
        r.count = Some(4);
        e.rrule = Some(r);
        let (rs, re) = range(Date::ymd(2026, 1, 1), Date::ymd(2026, 2, 1));
        let o = expand_all(&[e], rs, re, &Tz::fixed(0));
        assert_eq!(
            starts(&o),
            vec![
                Date::ymd(2026, 1, 1),
                Date::ymd(2026, 1, 3),
                Date::ymd(2026, 1, 5),
                Date::ymd(2026, 1, 7)
            ]
        );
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
        let o = expand_all(&[e], rs, re, &Tz::fixed(0));
        assert_eq!(
            starts(&o),
            vec![
                Date::ymd(2026, 12, 7),
                Date::ymd(2026, 12, 14),
                Date::ymd(2026, 12, 16)
            ]
        );
    }

    #[test]
    fn count_includes_excluded() {
        let mut e = ev("a", When::Floating(dt(2026, 1, 1, 9, 0)), None);
        let mut r = Rrule::new(Freq::Daily);
        r.count = Some(3);
        e.rrule = Some(r);
        e.exdates = vec![When::Floating(dt(2026, 1, 2, 9, 0))];
        let (rs, re) = range(Date::ymd(2026, 1, 1), Date::ymd(2026, 2, 1));
        assert_eq!(expand_all(&[e], rs, re, &Tz::fixed(0)).len(), 2);
    }

    #[test]
    fn monthly_nth_weekday_and_far_range_skip() {
        let mut e = ev("a", When::Floating(dt(2020, 1, 14, 9, 0)), None); // 2nd Tuesday
        let mut r = Rrule::new(Freq::Monthly);
        r.byday = vec![(Some(2), Weekday::Tue)];
        e.rrule = Some(r);
        let (rs, re) = range(Date::ymd(2026, 12, 1), Date::ymd(2027, 1, 1));
        let o = expand_all(&[e], rs, re, &Tz::fixed(0));
        assert_eq!(starts(&o), vec![Date::ymd(2026, 12, 8)]);
    }

    #[test]
    fn yearly_birthday_all_day_and_leap() {
        let mut e = ev("b", When::Date(Date::ymd(2000, 2, 29)), None);
        e.rrule = Some(Rrule::new(Freq::Yearly));
        let (rs, re) = range(Date::ymd(2026, 1, 1), Date::ymd(2029, 1, 1));
        let o = expand_all(&[e], rs, re, &Tz::fixed(0));
        assert_eq!(starts(&o), vec![Date::ymd(2028, 2, 29)]);
        assert!(o[0].all_day);
    }

    #[test]
    fn override_replaces_instance() {
        let mut m = ev(
            "m",
            When::Floating(dt(2026, 1, 1, 9, 0)),
            Some(When::Floating(dt(2026, 1, 1, 10, 0))),
        );
        m.rrule = Some(Rrule::new(Freq::Daily));
        let mut o = ev(
            "m",
            When::Floating(dt(2026, 1, 2, 15, 0)),
            Some(When::Floating(dt(2026, 1, 2, 16, 0))),
        );
        o.recurrence_id = Some(When::Floating(dt(2026, 1, 2, 9, 0)));
        o.summary = "moved".into();
        let (rs, re) = range(Date::ymd(2026, 1, 1), Date::ymd(2026, 1, 4));
        let v = expand_all(&[m, o], rs, re, &Tz::fixed(0));
        assert_eq!(v.len(), 3);
        assert_eq!(v[1].summary, "moved");
        assert_eq!(v[1].start, dt(2026, 1, 2, 15, 0));
        assert_eq!(v[1].recurrence_start, dt(2026, 1, 2, 9, 0));
    }

    #[test]
    fn multi_day_all_day_and_utc_shift() {
        let e = ev(
            "t",
            When::Date(Date::ymd(2026, 12, 24)),
            Some(When::Date(Date::ymd(2026, 12, 27))),
        );
        let (rs, re) = range(Date::ymd(2026, 12, 26), Date::ymd(2026, 12, 28));
        let o = expand_all(&[e], rs, re, &Tz::fixed(0));
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].last_day(), Date::ymd(2026, 12, 26));
        assert!(o[0].covers(Date::ymd(2026, 12, 26)) && !o[0].covers(Date::ymd(2026, 12, 27)));
        // UTC 23:30 at +2h lands on the next local day
        let (t, _) = Ndt::parse_ical("20261209T233000Z").unwrap();
        let u = ev("u", When::Utc(t), None);
        let (rs, re) = range(Date::ymd(2026, 12, 10), Date::ymd(2026, 12, 11));
        assert_eq!(expand_all(&[u], rs, re, &Tz::fixed(7200)).len(), 1);
    }
}
