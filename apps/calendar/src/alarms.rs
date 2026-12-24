//! Reminders: which alarms fired in a time window.

use crate::civil::Ndt;
use crate::event::{Event, Trigger};
use crate::expand::expand_all_with_events;
use crate::tz::Tz;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueAlarm {
    pub uid: String,
    pub summary: String,
    pub description: String,
    pub location: String,
    /// Local time the alarm fired.
    pub fire_at: Ndt,
    /// Local start of the occurrence it belongs to.
    pub occurrence_start: Ndt,
    pub all_day: bool,
}

/// Longest gap looked back by default (one day): after a long suspend we do not
/// flood the user with ancient alarms.
pub const DEFAULT_MAX_LOOKBACK_SECS: i64 = 86400;

/// Alarms that fired in the half-open window (`last_check`, `now`], both device-local
/// wall time. `last_check` is clamped to `max_lookback_secs` before `now`.
/// Alarm times for relative triggers are computed from occurrence start (or end).
/// Only events whose alarm falls in the window are returned, sorted by fire time.
/// Events further than 31 days before their end-relative trigger are not found.
///
/// The window is compared in UTC, so the repeated hour of a DST change does not
/// fire an alarm twice.
pub fn due_alarms(
    events: &[Event],
    last_check: Ndt,
    now: Ndt,
    tz: &Tz,
    max_lookback_secs: i64,
) -> Vec<DueAlarm> {
    due_alarms_utc(
        events,
        tz.local_to_utc(last_check).0,
        tz.local_to_utc(now).0,
        tz,
        max_lookback_secs,
    )
}

/// `due_alarms` with the window given as UTC unix seconds.
pub fn due_alarms_utc(
    events: &[Event],
    last_unix: i64,
    now_unix: i64,
    tz: &Tz,
    max_lookback_secs: i64,
) -> Vec<DueAlarm> {
    let last = last_unix.max(now_unix - max_lookback_secs);
    if now_unix <= last {
        return vec![];
    }
    let max_trig = events
        .iter()
        .flat_map(|e| e.alarms.iter())
        .map(|a| match a.trigger {
            Trigger::Relative { secs, .. } => secs.abs(),
            Trigger::Absolute(_) => 0,
        })
        .max()
        .unwrap_or(0);
    let lo = tz.utc_to_local(Ndt(last - max_trig - 31 * 86400));
    let hi = tz.utc_to_local(Ndt(now_unix + max_trig + 86400));
    let in_window = |fire_utc: i64| fire_utc > last && fire_utc <= now_unix;
    let mut out = Vec::new();
    for (occ, src) in expand_all_with_events(events, lo, hi, tz) {
        for a in &src.alarms {
            let fire = match a.trigger {
                Trigger::Relative { secs, from_end } => {
                    (if from_end { occ.end } else { occ.start }).add_secs(secs)
                }
                Trigger::Absolute(_) => continue, // handled below
            };
            if in_window(tz.local_to_utc(fire).0) {
                out.push(DueAlarm {
                    uid: occ.uid.clone(),
                    summary: occ.summary.clone(),
                    description: if a.description.is_empty() {
                        occ.summary.clone()
                    } else {
                        a.description.clone()
                    },
                    location: occ.location.clone(),
                    fire_at: fire,
                    occurrence_start: occ.start,
                    all_day: occ.all_day,
                });
            }
        }
    }
    // An absolute alarm belongs to the event itself, not to each occurrence.
    for e in events
        .iter()
        .filter(|e| e.recurrence_id.is_none() && !e.is_cancelled())
    {
        for a in &e.alarms {
            let Trigger::Absolute(t) = a.trigger else {
                continue;
            };
            if in_window(t.0) {
                out.push(DueAlarm {
                    uid: e.uid.clone(),
                    summary: e.summary.clone(),
                    description: if a.description.is_empty() {
                        e.summary.clone()
                    } else {
                        a.description.clone()
                    },
                    location: e.location.clone(),
                    fire_at: tz.utc_to_local(t),
                    occurrence_start: e.start.to_local(tz),
                    all_day: e.is_all_day(),
                });
            }
        }
    }
    out.sort_by(|a, b| (a.fire_at, &a.uid).cmp(&(b.fire_at, &b.uid)));
    out
}

/// Tracks the last check (UTC unix seconds) so each alarm fires once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReminderState {
    pub last_check_unix: i64,
    pub max_lookback_secs: i64,
}

impl ReminderState {
    /// Start at `now`: alarms before it are considered already seen.
    pub fn starting_at(now_unix: i64) -> ReminderState {
        ReminderState {
            last_check_unix: now_unix,
            max_lookback_secs: DEFAULT_MAX_LOOKBACK_SECS,
        }
    }

    /// Alarms due since the previous poll; advances the state.
    pub fn poll(&mut self, events: &[Event], now_unix: i64, tz: &Tz) -> Vec<DueAlarm> {
        let v = due_alarms_utc(
            events,
            self.last_check_unix,
            now_unix,
            tz,
            self.max_lookback_secs,
        );
        if now_unix > self.last_check_unix {
            self.last_check_unix = now_unix;
        }
        v
    }

    /// Unix seconds of the next alarm after the last check, if any within `horizon_secs`
    /// (lets the UI schedule a wakeup instead of polling).
    pub fn next_alarm_unix(&self, events: &[Event], tz: &Tz, horizon_secs: i64) -> Option<i64> {
        let v = due_alarms_utc(
            events,
            self.last_check_unix,
            self.last_check_unix + horizon_secs,
            tz,
            horizon_secs,
        );
        v.first().map(|a| tz.local_to_utc(a.fire_at).0)
    }

    pub fn to_text(&self) -> String {
        format!("{}\n", self.last_check_unix)
    }

    pub fn from_text(s: &str) -> Option<ReminderState> {
        let t = s.trim().parse().ok()?;
        Some(ReminderState {
            last_check_unix: t,
            max_lookback_secs: DEFAULT_MAX_LOOKBACK_SECS,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::civil::Date;
    use crate::event::{Alarm, When};
    use crate::rrule::{Freq, Rrule};

    fn t(d: u8, h: u32, m: u32) -> Ndt {
        Ndt::from_parts(Date::ymd(2026, 12, d), h, m, 0)
    }
    fn ev(uid: &str, start: Ndt, alarm_before: i64) -> Event {
        let mut e = Event::new(
            uid,
            When::Floating(start),
            Some(When::Floating(start.add_secs(3600))),
        );
        e.uid = uid.into();
        e.alarms.push(Alarm::before(alarm_before));
        e
    }

    #[test]
    fn fires_once_in_window() {
        let e = ev("a", t(9, 10, 0), 600); // fires 09:50
        assert!(due_alarms(
            std::slice::from_ref(&e),
            t(9, 9, 0),
            t(9, 9, 49),
            &Tz::fixed(0),
            86400
        )
        .is_empty());
        let v = due_alarms(
            std::slice::from_ref(&e),
            t(9, 9, 0),
            t(9, 9, 50),
            &Tz::fixed(0),
            86400,
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].fire_at, t(9, 9, 50));
        assert!(due_alarms(&[e], t(9, 9, 50), t(9, 10, 30), &Tz::fixed(0), 86400).is_empty());
    }

    #[test]
    fn recurring_and_all_day() {
        let mut e = ev("r", t(8, 9, 0), 900);
        let mut r = Rrule::new(Freq::Daily);
        r.count = Some(5);
        e.rrule = Some(r);
        let v = due_alarms(&[e], t(9, 0, 0), t(10, 0, 0), &Tz::fixed(0), 86400 * 2);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].occurrence_start, t(9, 9, 0));
        // all-day with trigger -PT9H fires 15:00 the day before? no: 15:00 previous day
        let mut d = Event::new("hol", When::Date(Date::ymd(2026, 12, 25)), None);
        d.uid = "hol".into();
        d.alarms.push(Alarm::before(9 * 3600));
        let v = due_alarms(&[d], t(24, 0, 0), t(25, 0, 0), &Tz::fixed(0), 86400);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].fire_at, t(24, 15, 0));
        assert!(v[0].all_day);
    }

    #[test]
    fn end_relative_absolute_and_lookback() {
        let mut e = ev("e", t(9, 10, 0), 0);
        e.alarms = vec![Alarm {
            trigger: Trigger::Relative {
                secs: 300,
                from_end: true,
            },
            action: "DISPLAY".into(),
            description: "after".into(),
            extra: vec![],
        }];
        let v = due_alarms(&[e], t(9, 0, 0), t(9, 12, 0), &Tz::fixed(0), 86400);
        assert_eq!(v[0].fire_at, t(9, 11, 5));
        assert_eq!(v[0].description, "after");
        let mut a = ev("abs", t(20, 10, 0), 0);
        a.alarms = vec![Alarm {
            trigger: Trigger::Absolute(t(9, 8, 0)),
            ..Alarm::before(0)
        }];
        // with +1h offset the absolute UTC 08:00 is local 09:00
        let v = due_alarms(
            std::slice::from_ref(&a),
            t(9, 8, 30),
            t(9, 9, 30),
            &Tz::fixed(3600),
            86400,
        );
        assert_eq!(v.len(), 1);
        // lookback clamps old alarms away
        assert!(due_alarms(&[a], t(1, 0, 0), t(9, 12, 0), &Tz::fixed(3600), 3600).is_empty());
    }

    #[test]
    fn state_polls_once_and_persists() {
        let e = ev("a", t(9, 10, 0), 600);
        let base = t(9, 9, 0).0;
        let mut s = ReminderState::starting_at(base);
        assert!(s
            .poll(std::slice::from_ref(&e), base + 60, &Tz::fixed(0))
            .is_empty());
        assert_eq!(
            s.poll(std::slice::from_ref(&e), t(9, 9, 55).0, &Tz::fixed(0))
                .len(),
            1
        );
        assert!(s
            .poll(std::slice::from_ref(&e), t(9, 10, 5).0, &Tz::fixed(0))
            .is_empty());
        assert_eq!(
            ReminderState::from_text(&s.to_text())
                .unwrap()
                .last_check_unix,
            s.last_check_unix
        );
        let s2 = ReminderState::starting_at(base);
        assert_eq!(
            s2.next_alarm_unix(&[e], &Tz::fixed(0), 7200),
            Some(t(9, 9, 50).0)
        );
    }
}
