//! Event model and conversion to/from iCalendar components.
//!
//! Time zones: the device has no tz database. A `TZID`-qualified time is treated as
//! floating local time (the TZID name is kept and written back unchanged). Only
//! `Z` times are shifted by the configured UTC offset.

use crate::civil::{Date, Ndt};
use crate::error::{Error, Result};
use crate::ical::*;
use crate::rrule::Rrule;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// All-day date.
    Date(Date),
    /// Floating (or TZID-qualified, treated as local) wall time.
    Floating(Ndt),
    /// UTC time (`Z`).
    Utc(Ndt),
}

impl When {
    pub fn is_date(&self) -> bool {
        matches!(self, When::Date(_))
    }
    /// Local wall time for a UTC offset in seconds (dates map to midnight).
    pub fn to_local(&self, off: i32) -> Ndt {
        match self {
            When::Date(d) => d.midnight(),
            When::Floating(t) => *t,
            When::Utc(t) => t.shift(off),
        }
    }
    pub fn local_date(&self, off: i32) -> Date {
        self.to_local(off).date()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// Seconds relative to start (or end); negative = before.
    Relative { secs: i64, from_end: bool },
    /// Absolute UTC time.
    Absolute(Ndt),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alarm {
    pub trigger: Trigger,
    pub action: String,
    pub description: String,
    /// Unknown VALARM properties (REPEAT, DURATION, ...), preserved.
    pub extra: Vec<Prop>,
}

impl Alarm {
    pub fn before(secs_before: i64) -> Alarm {
        Alarm {
            trigger: Trigger::Relative { secs: -secs_before, from_end: false },
            action: "DISPLAY".into(),
            description: String::new(),
            extra: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub uid: String,
    /// UTC.
    pub dtstamp: Option<Ndt>,
    pub start: When,
    pub end: Option<When>,
    /// DURATION in seconds (used when `end` is None).
    pub duration: Option<i64>,
    /// TZID seen on DTSTART/DTEND; written back for floating times.
    pub tzid: Option<String>,
    pub summary: String,
    pub description: String,
    pub location: String,
    pub rrule: Option<Rrule>,
    pub exdates: Vec<When>,
    /// Set on override instances of a recurring event.
    pub recurrence_id: Option<When>,
    pub alarms: Vec<Alarm>,
    /// Unknown properties (CATEGORIES, STATUS, RDATE, X-*, ...), preserved.
    pub extra: Vec<Prop>,
    /// Unknown sub-components, preserved.
    pub extra_components: Vec<Component>,
}

static UID_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A unique id: time + pid + counter, `@rosie`-suffixed.
pub fn generate_uid() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = UID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{:x}-{:x}@rosie", nanos, std::process::id(), n)
}

impl Event {
    /// New event with a fresh UID.
    pub fn new(summary: &str, start: When, end: Option<When>) -> Event {
        Event {
            uid: generate_uid(),
            dtstamp: None,
            start,
            end,
            duration: None,
            tzid: None,
            summary: summary.to_string(),
            description: String::new(),
            location: String::new(),
            rrule: None,
            exdates: vec![],
            recurrence_id: None,
            alarms: vec![],
            extra: vec![],
            extra_components: vec![],
        }
    }

    pub fn is_all_day(&self) -> bool {
        self.start.is_date()
    }

    /// Length in seconds as local wall time (all-day events are at least one day).
    pub fn span_secs(&self, off: i32) -> i64 {
        let s = self.start.to_local(off);
        let mut span = if let Some(e) = &self.end {
            (e.to_local(off).0 - s.0).max(0)
        } else if let Some(d) = self.duration {
            d.max(0)
        } else {
            0
        };
        if self.is_all_day() && span < 86400 {
            span = 86400;
        }
        span
    }

    pub fn from_component(c: &Component) -> Result<Event> {
        let mut uid = None;
        let mut ev = Event::new("", When::Date(Date::ymd(1970, 1, 1)), None);
        let mut start = None;
        for p in &c.props {
            match p.name.as_str() {
                "UID" => uid = Some(unescape_text(&p.value)),
                "DTSTAMP" => {
                    ev.dtstamp = Ndt::parse_ical(&p.value).ok().map(|x| x.0);
                }
                "DTSTART" => {
                    start = Some(parse_when(p)?);
                    if let Some(t) = p.param("TZID") {
                        ev.tzid = Some(t.to_string());
                    }
                }
                "DTEND" => {
                    ev.end = Some(parse_when(p)?);
                    if ev.tzid.is_none() {
                        ev.tzid = p.param("TZID").map(str::to_string);
                    }
                }
                "DURATION" => ev.duration = Some(parse_duration(&p.value)?),
                "SUMMARY" => ev.summary = unescape_text(&p.value),
                "DESCRIPTION" => ev.description = unescape_text(&p.value),
                "LOCATION" => ev.location = unescape_text(&p.value),
                "RRULE" => match Rrule::parse(&p.value) {
                    Ok(r) if ev.rrule.is_none() => ev.rrule = Some(r),
                    _ => ev.extra.push(p.clone()),
                },
                "EXDATE" => {
                    for v in p.value.split(',').filter(|v| !v.is_empty()) {
                        let mut q = p.clone();
                        q.value = v.to_string();
                        ev.exdates.push(parse_when(&q)?);
                    }
                }
                "RECURRENCE-ID" => ev.recurrence_id = Some(parse_when(p)?),
                _ => ev.extra.push(p.clone()),
            }
        }
        for ch in &c.children {
            match (ch.name.as_str(), parse_alarm(ch)) {
                ("VALARM", Some(a)) => ev.alarms.push(a),
                _ => ev.extra_components.push(ch.clone()),
            }
        }
        ev.uid = uid.filter(|u| !u.is_empty()).ok_or_else(|| Error::Parse("VEVENT without UID".into()))?;
        ev.start = start.ok_or_else(|| Error::Parse("VEVENT without DTSTART".into()))?;
        Ok(ev)
    }

    pub fn to_component(&self) -> Component {
        let mut c = Component::new("VEVENT");
        c.props.push(Prop::new("UID", escape_text(&self.uid)));
        if let Some(t) = self.dtstamp {
            c.props.push(Prop::new("DTSTAMP", format!("{}Z", t.to_ical())));
        }
        c.props.push(when_prop("DTSTART", &self.start, self.tzid.as_deref()));
        if let Some(e) = &self.end {
            c.props.push(when_prop("DTEND", e, self.tzid.as_deref()));
        } else if let Some(d) = self.duration {
            c.props.push(Prop::new("DURATION", format_duration(d)));
        }
        if let Some(r) = &self.recurrence_id {
            c.props.push(when_prop("RECURRENCE-ID", r, self.tzid.as_deref()));
        }
        for (k, v) in [("SUMMARY", &self.summary), ("DESCRIPTION", &self.description), ("LOCATION", &self.location)] {
            if !v.is_empty() {
                c.props.push(Prop::new(k, escape_text(v)));
            }
        }
        if let Some(r) = &self.rrule {
            c.props.push(Prop::new("RRULE", r.to_value()));
        }
        for x in &self.exdates {
            c.props.push(when_prop("EXDATE", x, self.tzid.as_deref()));
        }
        c.props.extend(self.extra.iter().cloned());
        for a in &self.alarms {
            c.children.push(alarm_component(a));
        }
        c.children.extend(self.extra_components.iter().cloned());
        c
    }
}

fn parse_when(p: &Prop) -> Result<When> {
    let v = p.value.trim();
    if p.param("VALUE").is_some_and(|x| x.eq_ignore_ascii_case("DATE")) || v.len() == 8 {
        return Ok(When::Date(Date::parse_ical(v)?));
    }
    let (t, utc) = Ndt::parse_ical(v)?;
    Ok(if utc { When::Utc(t) } else { When::Floating(t) })
}

fn when_prop(name: &str, w: &When, tzid: Option<&str>) -> Prop {
    match w {
        When::Date(d) => Prop::new(name, d.to_ical()).with_param("VALUE", "DATE"),
        When::Utc(t) => Prop::new(name, format!("{}Z", t.to_ical())),
        When::Floating(t) => {
            let p = Prop::new(name, t.to_ical());
            match tzid {
                Some(z) => p.with_param("TZID", z),
                None => p,
            }
        }
    }
}

fn parse_alarm(c: &Component) -> Option<Alarm> {
    let mut trigger = None;
    let mut a = Alarm { trigger: Trigger::Relative { secs: 0, from_end: false }, action: "DISPLAY".into(), description: String::new(), extra: vec![] };
    for p in &c.props {
        match p.name.as_str() {
            "TRIGGER" => {
                let abs = p.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE-TIME"));
                trigger = if abs {
                    Ndt::parse_ical(p.value.trim()).ok().map(|x| Trigger::Absolute(x.0))
                } else {
                    parse_duration(&p.value).ok().map(|secs| Trigger::Relative {
                        secs,
                        from_end: p.param("RELATED").is_some_and(|v| v.eq_ignore_ascii_case("END")),
                    })
                };
                trigger.as_ref()?;
            }
            "ACTION" => a.action = p.value.trim().to_ascii_uppercase(),
            "DESCRIPTION" => a.description = unescape_text(&p.value),
            _ => a.extra.push(p.clone()),
        }
    }
    a.trigger = trigger?;
    if !c.children.is_empty() {
        return None; // unusual; keep as an opaque component
    }
    Some(a)
}

fn alarm_component(a: &Alarm) -> Component {
    let mut c = Component::new("VALARM");
    c.props.push(Prop::new("ACTION", a.action.clone()));
    c.props.push(match &a.trigger {
        Trigger::Relative { secs, from_end } => {
            let p = Prop::new("TRIGGER", format_duration(*secs));
            if *from_end {
                p.with_param("RELATED", "END")
            } else {
                p
            }
        }
        Trigger::Absolute(t) => Prop::new("TRIGGER", format!("{}Z", t.to_ical())).with_param("VALUE", "DATE-TIME"),
    });
    let d = if a.description.is_empty() { "Reminder" } else { &a.description };
    c.props.push(Prop::new("DESCRIPTION", escape_text(d)));
    c.props.extend(a.extra.iter().cloned());
    c
}

/// A parsed iCalendar file: VCALENDAR-level properties plus its items in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calendar {
    pub props: Vec<Prop>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Event(Box<Event>),
    /// VTIMEZONE, VTODO, malformed VEVENTs, ...: preserved verbatim.
    Other(Component),
}

impl Calendar {
    pub fn new() -> Calendar {
        Calendar {
            props: vec![Prop::new("VERSION", "2.0"), Prop::new("PRODID", "-//rosie//calendar//EN")],
            items: vec![],
        }
    }

    pub fn parse(text: &str) -> Result<Calendar> {
        let mut cal = Calendar { props: vec![], items: vec![] };
        let mut first = true;
        for top in parse_components(text)? {
            let (props, children) = if top.name == "VCALENDAR" {
                (top.props, top.children)
            } else {
                (vec![], vec![top])
            };
            if first {
                cal.props = props;
                first = false;
            }
            for ch in children {
                if ch.name == "VEVENT" {
                    match Event::from_component(&ch) {
                        Ok(e) => cal.items.push(Item::Event(Box::new(e))),
                        Err(_) => cal.items.push(Item::Other(ch)),
                    }
                } else {
                    cal.items.push(Item::Other(ch));
                }
            }
        }
        if cal.props.is_empty() {
            cal.props = Calendar::new().props;
        }
        Ok(cal)
    }

    pub fn to_ics(&self) -> String {
        let mut c = Component::new("VCALENDAR");
        c.props = self.props.clone();
        for it in &self.items {
            c.children.push(match it {
                Item::Event(e) => e.to_component(),
                Item::Other(o) => o.clone(),
            });
        }
        let mut out = String::new();
        write_component(&c, &mut out);
        out
    }

    pub fn events(&self) -> impl Iterator<Item = &Event> {
        self.items.iter().filter_map(|i| match i {
            Item::Event(e) => Some(&**e),
            _ => None,
        })
    }
}

impl Default for Calendar {
    fn default() -> Self {
        Calendar::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rrule::Freq;

    const SAMPLE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//x//y//EN\r\nCALSCALE:GREGORIAN\r\n\
BEGIN:VTIMEZONE\r\nTZID:Europe/Paris\r\nEND:VTIMEZONE\r\n\
BEGIN:VEVENT\r\nUID:abc@x\r\nDTSTAMP:20261201T000000Z\r\nDTSTART;TZID=Europe/Paris:20261210T090000\r\n\
DTEND;TZID=Europe/Paris:20261210T100000\r\nSUMMARY:Team\\, sync\r\nDESCRIPTION:line1\\nline2 with a really long tail that needs to be folded across several physical lines for sure ok\r\n\
LOCATION:Room 1\r\nRRULE:FREQ=WEEKLY;COUNT=3;BYDAY=TH\r\nEXDATE:20261217T090000\r\nCATEGORIES:A,B\r\nX-CUSTOM;P=1:hello\r\n\
BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT10M\r\nDESCRIPTION:Soon\r\nREPEAT:2\r\nEND:VALARM\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn parse_fields() {
        let cal = Calendar::parse(SAMPLE).unwrap();
        let e = cal.events().next().unwrap();
        assert_eq!(e.uid, "abc@x");
        assert_eq!(e.summary, "Team, sync");
        assert!(e.description.starts_with("line1\nline2"));
        assert_eq!(e.tzid.as_deref(), Some("Europe/Paris"));
        assert!(matches!(e.start, When::Floating(_)));
        assert_eq!(e.rrule.as_ref().unwrap().freq, Freq::Weekly);
        assert_eq!(e.exdates.len(), 1);
        assert_eq!(e.alarms.len(), 1);
        assert_eq!(e.alarms[0].trigger, Trigger::Relative { secs: -600, from_end: false });
        assert_eq!(e.alarms[0].extra.len(), 1);
        assert_eq!(e.extra.len(), 2); // CATEGORIES, X-CUSTOM
        assert_eq!(e.span_secs(0), 3600);
    }

    #[test]
    fn round_trip_is_stable_and_preserves_unknown() {
        let cal = Calendar::parse(SAMPLE).unwrap();
        let out = cal.to_ics();
        let again = Calendar::parse(&out).unwrap();
        assert_eq!(cal, again);
        assert_eq!(again.to_ics(), out);
        assert!(out.contains("CALSCALE:GREGORIAN"));
        assert!(out.contains("BEGIN:VTIMEZONE"));
        assert!(out.contains("X-CUSTOM;P=1:hello"));
        assert!(out.contains("REPEAT:2"));
        assert!(out.contains("DTSTART;TZID=Europe/Paris:20261210T090000"));
        for l in out.split("\r\n") {
            assert!(l.len() <= 75);
        }
    }

    #[test]
    fn multiple_vevents_in_one_file() {
        let t = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:m\nDTSTART:20260101T100000Z\nRRULE:FREQ=DAILY\nEND:VEVENT\n\
BEGIN:VEVENT\nUID:m\nRECURRENCE-ID:20260102T100000Z\nDTSTART:20260102T120000Z\nSUMMARY:moved\nEND:VEVENT\nEND:VCALENDAR\n";
        let cal = Calendar::parse(t).unwrap();
        assert_eq!(cal.events().count(), 2);
        assert!(cal.events().nth(1).unwrap().recurrence_id.is_some());
    }

    #[test]
    fn all_day_and_bad_events() {
        let t = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:d\nDTSTART;VALUE=DATE:20260301\nEND:VEVENT\n\
BEGIN:VEVENT\nSUMMARY:no uid\nDTSTART:20260301T000000\nEND:VEVENT\nEND:VCALENDAR\n";
        let cal = Calendar::parse(t).unwrap();
        let e = cal.events().next().unwrap();
        assert!(e.is_all_day());
        assert_eq!(e.span_secs(0), 86400);
        assert_eq!(cal.events().count(), 1);
        assert_eq!(cal.items.len(), 2); // bad VEVENT kept as Other
        assert!(cal.to_ics().contains("no uid"));
    }

    #[test]
    fn utc_to_local() {
        let (t, _) = Ndt::parse_ical("20261209T233000Z").unwrap();
        let w = When::Utc(t);
        assert_eq!(w.local_date(3600), Date::ymd(2026, 12, 10));
        assert_eq!(w.local_date(0), Date::ymd(2026, 12, 9));
    }

    #[test]
    fn unsupported_rrule_preserved() {
        let t = "BEGIN:VEVENT\nUID:h\nDTSTART:20260101T100000Z\nRRULE:FREQ=HOURLY\nEND:VEVENT\n";
        let cal = Calendar::parse(t).unwrap();
        let e = cal.events().next().unwrap();
        assert!(e.rrule.is_none());
        assert!(cal.to_ics().contains("RRULE:FREQ=HOURLY"));
    }

    #[test]
    fn duration_events_and_new() {
        let t = "BEGIN:VEVENT\nUID:du\nDTSTART:20260101T100000Z\nDURATION:PT90M\nEND:VEVENT\n";
        let e = Calendar::parse(t).unwrap().events().next().unwrap().clone();
        assert_eq!(e.span_secs(0), 5400);
        assert!(e.to_component().props.iter().any(|p| p.name == "DURATION"));
        assert_ne!(generate_uid(), generate_uid());
    }
}
