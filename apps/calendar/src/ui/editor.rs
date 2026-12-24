//! Editor state: pure data and rules, no drawing. Converts to and from `Event`.

use crate::civil::{Date, Ndt};
use crate::event::{Alarm, Event, Trigger, When};
use crate::rrule::{Freq, Rrule};
use crate::tz::Tz;
use rosie_app::rosie_ui::widget::KeyboardState;

/// Reminder choices, seconds before start (None = no reminder).
pub const REMINDERS: [Option<i64>; 7] = [
    None,
    Some(0),
    Some(300),
    Some(900),
    Some(1800),
    Some(3600),
    Some(86400),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    None,
    Title,
    Location,
    Description,
}

#[derive(Clone, Debug)]
pub struct Editor {
    /// The stored event being edited (None for a new one); keeps unknown properties.
    pub base: Option<Event>,
    pub title: String,
    pub location: String,
    pub description: String,
    /// Cursor (char index) in the focused field.
    pub cursor: usize,
    pub date: Date,
    /// Minutes since local midnight.
    pub start_min: i32,
    pub dur_min: i32,
    pub all_day: bool,
    /// Length in days when all-day (at least 1).
    pub days: i32,
    pub repeat: Option<Freq>,
    pub repeat_touched: bool,
    pub reminders: Vec<Option<i64>>,
    pub reminder_idx: usize,
    pub reminder_touched: bool,
    pub focus: Focus,
    pub kb: KeyboardState,
    /// Calendar the event is (or will be) saved in; 0 = Local.
    pub cal: u32,
    /// Calendar it was loaded from (a different `cal` on save means a move).
    pub orig_cal: u32,
    /// Calendars the picker cycles through (empty or one entry hides the row).
    pub targets: Vec<u32>,
    /// (date, start minute, length minutes) as loaded, to keep an untouched time exactly.
    orig: Option<(Date, i32, i32)>,
}

pub fn reminder_text(r: Option<i64>) -> String {
    match r {
        None => "None".into(),
        Some(0) => "At start".into(),
        Some(s) if s % 86400 == 0 => format!("{} d before", s / 86400),
        Some(s) if s % 3600 == 0 => format!("{} h before", s / 3600),
        Some(s) => format!("{} min before", s / 60),
    }
}

pub fn repeat_text(f: Option<Freq>) -> &'static str {
    match f {
        None => "Never",
        Some(Freq::Daily) => "Daily",
        Some(Freq::Weekly) => "Weekly",
        Some(Freq::Monthly) => "Monthly",
        Some(Freq::Yearly) => "Yearly",
    }
}

impl Editor {
    pub fn new_event(date: Date, hour: i32, _tz: &Tz) -> Editor {
        Editor {
            base: None,
            title: String::new(),
            location: String::new(),
            description: String::new(),
            cursor: 0,
            date,
            start_min: hour * 60,
            dur_min: 60,
            all_day: false,
            days: 1,
            repeat: None,
            repeat_touched: false,
            reminders: REMINDERS.to_vec(),
            reminder_idx: 0,
            reminder_touched: false,
            focus: Focus::Title,
            kb: KeyboardState::default(),
            cal: 0,
            orig_cal: 0,
            targets: vec![],
            orig: None,
        }
    }

    pub fn from_event(ev: &Event, tz: &Tz) -> Editor {
        let local = ev.start.to_local(tz);
        let span = ev.span_secs(tz);
        let mut reminders = REMINDERS.to_vec();
        let mut idx = 0;
        let first = ev.alarms.iter().find_map(|a| match a.trigger {
            Trigger::Relative {
                secs,
                from_end: false,
            } if secs <= 0 => Some(-secs),
            _ => None,
        });
        if let Some(s) = first {
            idx = reminders
                .iter()
                .position(|r| *r == Some(s))
                .unwrap_or_else(|| {
                    reminders.push(Some(s));
                    reminders.len() - 1
                });
        }
        Editor {
            base: Some(ev.clone()),
            title: ev.summary.clone(),
            location: ev.location.clone(),
            description: ev.description.clone(),
            cursor: 0,
            date: local.date(),
            start_min: (local.secs_of_day() / 60) as i32,
            dur_min: (span / 60) as i32,
            all_day: ev.is_all_day(),
            days: ((span / 86400) as i32).max(1),
            repeat: ev.rrule.as_ref().map(|r| r.freq),
            repeat_touched: false,
            reminders,
            reminder_idx: idx,
            reminder_touched: false,
            focus: Focus::None,
            kb: KeyboardState::default(),
            cal: ev.cal,
            orig_cal: ev.cal,
            targets: vec![],
            orig: Some((
                local.date(),
                (local.secs_of_day() / 60) as i32,
                (span / 60) as i32,
            )),
        }
    }

    /// Set the calendar choices and the current one.
    pub fn set_calendars(&mut self, targets: Vec<u32>, cal: u32) {
        self.targets = targets;
        self.cal = cal;
        if self.base.is_none() {
            self.orig_cal = cal;
        }
    }

    /// Next writable calendar (wraps).
    pub fn cycle_calendar(&mut self) {
        if self.targets.is_empty() {
            return;
        }
        let at = self.targets.iter().position(|c| *c == self.cal);
        self.cal = self.targets[at.map_or(0, |i| (i + 1) % self.targets.len())];
    }

    pub fn start_text(&self) -> String {
        super::clock(self.start_min as i64)
    }

    pub fn length_text(&self) -> String {
        if self.all_day {
            return if self.days == 1 {
                "1 day".into()
            } else {
                format!("{} days", self.days)
            };
        }
        match (self.dur_min / 60, self.dur_min % 60) {
            (0, 0) => "none".into(),
            (0, m) => format!("{m} min"),
            (h, 0) => format!("{h} h"),
            (h, m) => format!("{h} h {m} min"),
        }
    }

    pub fn step_days(&mut self, d: i64) {
        self.date = self.date.add_days(d);
    }
    pub fn step_months(&mut self, d: i64) {
        self.date = self.date.add_months(d);
    }
    /// Move the start by `m` minutes, carrying into the date.
    pub fn step_start(&mut self, m: i32) {
        let t = self.start_min + m;
        self.date = self.date.add_days(t.div_euclid(1440) as i64);
        self.start_min = t.rem_euclid(1440);
    }
    pub fn step_length(&mut self, delta: i32) {
        if self.all_day {
            self.days = (self.days + delta).max(1);
        } else {
            self.dur_min = (self.dur_min + delta).clamp(0, 14 * 24 * 60);
        }
    }
    pub fn toggle_all_day(&mut self) {
        self.all_day = !self.all_day;
    }
    pub fn cycle_repeat(&mut self) {
        self.repeat_touched = true;
        self.repeat = match self.repeat {
            None => Some(Freq::Daily),
            Some(Freq::Daily) => Some(Freq::Weekly),
            Some(Freq::Weekly) => Some(Freq::Monthly),
            Some(Freq::Monthly) => Some(Freq::Yearly),
            Some(Freq::Yearly) => None,
        };
    }
    pub fn cycle_reminder(&mut self) {
        self.reminder_touched = true;
        self.reminder_idx = (self.reminder_idx + 1) % self.reminders.len();
    }
    pub fn reminder(&self) -> Option<i64> {
        self.reminders[self.reminder_idx]
    }

    /// Focus a field with the cursor at `pos` (None = end of text).
    pub fn focus_at(&mut self, f: Focus, pos: Option<usize>) {
        self.focus = f;
        self.cursor = pos.unwrap_or(usize::MAX);
        let n = self.focused_text().map(|t| t.chars().count()).unwrap_or(0);
        self.cursor = self.cursor.min(n);
    }

    /// The text of the focused field, if any.
    pub fn focused_text(&mut self) -> Option<&mut String> {
        match self.focus {
            Focus::Title => Some(&mut self.title),
            Focus::Location => Some(&mut self.location),
            Focus::Description => Some(&mut self.description),
            Focus::None => None,
        }
    }

    /// Build the event to store. Untouched repeat/reminder settings keep the
    /// original rule and alarms; an untouched time keeps its original value and
    /// zone, an edited one is converted from device-local time back into the
    /// event's own zone (new events: the device zone, else UTC / floating).
    pub fn to_event(&self, tz: &Tz) -> Event {
        let mut ev = self
            .base
            .clone()
            .unwrap_or_else(|| Event::new("", When::Date(self.date), None));
        ev.summary = self.title.trim().to_string();
        ev.location = self.location.trim().to_string();
        ev.description = self.description.trim().to_string();
        let recurring = if self.repeat_touched {
            self.repeat.is_some()
        } else {
            ev.rrule.is_some() || self.repeat.is_some()
        };
        let unchanged = self.orig == Some((self.date, self.start_min, self.dur_min))
            && self.base.as_ref().is_some_and(|b| !b.is_all_day())
            && !self.all_day;
        if unchanged {
            // keep start, end and duration as stored
        } else if self.all_day {
            ev.duration = None;
            ev.start = When::Date(self.date);
            ev.end = (self.days > 1).then(|| When::Date(self.date.add_days(self.days as i64)));
        } else {
            ev.duration = None;
            let start = Ndt(self.date.midnight().0 + self.start_min as i64 * 60);
            let end = start.add_secs(self.dur_min as i64 * 60);
            let pref = match self.base.as_ref().map(|b| &b.start) {
                Some(When::Zoned(_, z)) => Some(z.to_string()),
                _ => None,
            };
            let was_floating = matches!(
                self.base.as_ref().map(|b| &b.start),
                Some(When::Floating(_))
            );
            let was_utc = matches!(self.base.as_ref().map(|b| &b.start), Some(When::Utc(_)));
            let make = |t: Ndt| {
                if was_floating {
                    When::Floating(t)
                } else if was_utc {
                    When::Utc(tz.local_to_utc(t))
                } else {
                    tz.when_for_local(t, pref.as_deref(), recurring)
                }
            };
            ev.start = make(start);
            ev.end = (self.dur_min > 0).then(|| make(end));
        }
        if self.repeat_touched {
            ev.rrule = self.repeat.map(Rrule::new);
            ev.exdates.clear();
        }
        if self.reminder_touched {
            ev.alarms = self
                .reminder()
                .map(|s| {
                    let mut a = Alarm::before(s);
                    a.description = ev.summary.clone();
                    vec![a]
                })
                .unwrap_or_default();
        }
        ev
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_event_builds_timed_event() {
        let tz = Tz::fixed(0);
        let mut e = Editor::new_event(Date::ymd(2026, 12, 9), 9, &tz);
        e.title = "  Dentist ".into();
        e.step_start(90);
        e.step_length(30);
        e.cycle_repeat();
        e.cycle_repeat();
        e.cycle_reminder();
        e.cycle_reminder();
        e.cycle_reminder();
        let ev = e.to_event(&tz);
        assert_eq!(ev.summary, "Dentist");
        assert_eq!(
            ev.start,
            When::Floating(Ndt::from_parts(Date::ymd(2026, 12, 9), 10, 30, 0))
        );
        assert_eq!(ev.span_secs(&tz), 5400);
        assert_eq!(ev.rrule.unwrap().freq, Freq::Weekly);
        assert_eq!(
            ev.alarms[0].trigger,
            Trigger::Relative {
                secs: -900,
                from_end: false
            }
        );
    }

    #[test]
    fn calendar_picker_cycles_and_wraps() {
        let mut e = Editor::new_event(Date::ymd(2026, 12, 9), 9, &Tz::fixed(0));
        e.set_calendars(vec![0, 2, 3], 0);
        e.cycle_calendar();
        assert_eq!(e.cal, 2);
        e.cycle_calendar();
        e.cycle_calendar();
        assert_eq!(e.cal, 0);
    }

    #[test]
    fn start_carries_into_date() {
        let mut e = Editor::new_event(Date::ymd(2026, 12, 31), 23, &Tz::fixed(0));
        e.step_start(120);
        assert_eq!((e.date, e.start_min), (Date::ymd(2027, 1, 1), 60));
        e.step_start(-120);
        assert_eq!((e.date, e.start_min), (Date::ymd(2026, 12, 31), 23 * 60));
    }

    #[test]
    fn editing_preserves_unknown_and_untouched_rules() {
        let text = "BEGIN:VEVENT\nUID:x\nDTSTART:20261210T090000Z\nDTEND:20261210T100000Z\nSUMMARY:S\n\
RRULE:FREQ=WEEKLY;BYDAY=TH,FR;COUNT=4\nCATEGORIES:A\nBEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT10M\nEND:VALARM\nEND:VEVENT\n";
        let ev = crate::event::Calendar::parse(text)
            .unwrap()
            .events()
            .next()
            .unwrap()
            .clone();
        let tz = Tz::fixed(3600);
        let mut e = Editor::from_event(&ev, &tz);
        assert_eq!(e.start_text(), "10:00");
        assert_eq!(reminder_text(e.reminder()), "10 min before");
        e.title = "T".into();
        e.step_start(60);
        let out = e.to_event(&tz);
        assert_eq!(out.rrule, ev.rrule);
        assert_eq!(out.alarms, ev.alarms);
        assert_eq!(out.extra, ev.extra);
        // stays UTC: local 11:00 at +1h is 10:00Z
        assert_eq!(out.start.to_local(&tz).hms(), (11, 0, 0));
        assert!(matches!(out.start, When::Utc(_)));
    }

    #[test]
    fn new_events_use_the_device_zone_or_utc() {
        let paris = Tz::iana_in("Europe/Paris", None).unwrap();
        let mut e = Editor::new_event(Date::ymd(2026, 7, 1), 9, &paris);
        e.title = "x".into();
        let ev = e.to_event(&paris);
        assert_eq!(
            ev.start,
            When::Zoned(
                Ndt::from_parts(Date::ymd(2026, 7, 1), 9, 0, 0),
                "Europe/Paris".into()
            )
        );
        assert_eq!(ev.end.as_ref().and_then(|w| w.tzid()), Some("Europe/Paris"));
        // fixed offset: non-recurring -> UTC
        let fixed = Tz::fixed(7200);
        let ev = Editor::new_event(Date::ymd(2026, 7, 1), 9, &fixed).to_event(&fixed);
        assert_eq!(
            ev.start,
            When::Utc(Ndt::from_parts(Date::ymd(2026, 7, 1), 7, 0, 0))
        );
    }

    #[test]
    fn editing_keeps_the_original_zone() {
        let text = "BEGIN:VEVENT\nUID:z\nDTSTART;TZID=America/New_York:20261210T090000\nDTEND;TZID=America/New_York:20261210T100000\nSUMMARY:S\nEND:VEVENT\n";
        let ev = crate::event::Calendar::parse(text)
            .unwrap()
            .events()
            .next()
            .unwrap()
            .clone();
        let paris = Tz::iana_in("Europe/Paris", None).unwrap();
        let mut e = Editor::from_event(&ev, &paris);
        assert_eq!(e.start_text(), "15:00"); // 09:00 New York shown in Paris time
                                             // untouched time is written back exactly
        assert_eq!(e.to_event(&paris).start, ev.start);
        e.step_start(60); // 16:00 Paris = 10:00 New York
        let out = e.to_event(&paris);
        assert_eq!(
            out.start,
            When::Zoned(
                Ndt::from_parts(Date::ymd(2026, 12, 10), 10, 0, 0),
                "America/New_York".into()
            )
        );
        assert_eq!(out.end.unwrap().tzid(), Some("America/New_York"));
    }

    #[test]
    fn all_day_conversion() {
        let tz = Tz::fixed(0);
        let mut e = Editor::new_event(Date::ymd(2026, 12, 24), 9, &tz);
        e.toggle_all_day();
        e.step_length(2);
        let ev = e.to_event(&tz);
        assert_eq!(ev.start, When::Date(Date::ymd(2026, 12, 24)));
        assert_eq!(ev.end, Some(When::Date(Date::ymd(2026, 12, 27))));
        assert_eq!(e.length_text(), "3 days");
        e.step_length(-9);
        assert_eq!(e.days, 1);
        assert_eq!(e.to_event(&tz).end, None);
    }
}

#[cfg(test)]
mod cursor_tests {
    use super::*;

    #[test]
    fn mid_text_editing() {
        use rosie_app::rosie_ui::widget::KeyPress;
        let mut e = Editor::new_event(Date::ymd(2026, 12, 9), 9, &Tz::fixed(0));
        e.title = "Dentst".into();
        e.focus_at(Focus::Title, Some(4));
        e.title = "Dentst".into();
        let mut kb = e.kb;
        let mut cur = e.cursor;
        kb.apply_at(KeyPress::Char('i'), e.focused_text().unwrap(), &mut cur);
        assert_eq!((e.title.as_str(), cur), ("Dentist", 5));
        e.focus_at(Focus::Description, None);
        assert_eq!(e.cursor, 0);
    }
}
