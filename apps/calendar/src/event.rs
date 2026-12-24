//! Event model and conversion to/from iCalendar components.
//!
//! Time zones: a time carries its zone in [`When`]: `Utc` (`Z`), `Zoned` (a `TZID`),
//! `Floating` (device-local wall time) or an all-day `Date`. Converting to device
//! wall time needs a [`Tz`]; a `Zoned` time whose TZID cannot be resolved behaves
//! like a floating one (the TZID is still written back unchanged).
//!
//! Round trip: every property, parameter and component the model does not
//! understand is kept (`extra`, `params`, `extra_components`) and written back.

use crate::civil::{Date, Ndt};
use crate::error::{Error, Result};
use crate::ical::*;
use crate::rrule::Rrule;
use crate::tz::Tz;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum When {
    /// All-day date.
    Date(Date),
    /// Floating wall time: the same wall clock time in every zone (device-local here).
    Floating(Ndt),
    /// UTC time (`Z`).
    Utc(Ndt),
    /// Wall time in the named zone (`TZID=...`). The name is kept verbatim.
    Zoned(Ndt, Arc<str>),
}

impl When {
    pub fn is_date(&self) -> bool {
        matches!(self, When::Date(_))
    }

    /// The TZID of a zoned time.
    pub fn tzid(&self) -> Option<&str> {
        match self {
            When::Zoned(_, z) => Some(z),
            _ => None,
        }
    }

    /// True when the value is a wall time without a usable zone (floating, or a
    /// TZID that does not resolve): it is shown as device-local time as written.
    pub fn is_wall(&self, tz: &Tz) -> bool {
        match self {
            When::Floating(_) => true,
            When::Zoned(_, z) => !tz.is_known(z),
            _ => false,
        }
    }

    /// The UTC instant; `None` for dates. Floating times are taken as device-local.
    pub fn instant(&self, tz: &Tz) -> Option<Ndt> {
        match self {
            When::Date(_) => None,
            When::Floating(t) => Some(tz.local_to_utc(*t)),
            When::Utc(t) => Some(*t),
            When::Zoned(t, z) => Some(tz.wall_to_utc(z, *t).unwrap_or_else(|| tz.local_to_utc(*t))),
        }
    }

    /// Device-local wall time (dates map to midnight).
    pub fn to_local(&self, tz: &Tz) -> Ndt {
        match self {
            When::Date(d) => d.midnight(),
            When::Floating(t) => *t,
            When::Utc(t) => tz.utc_to_local(*t),
            When::Zoned(t, z) => match tz.wall_to_utc(z, *t) {
                Some(u) => tz.utc_to_local(u),
                None => *t,
            },
        }
    }

    pub fn local_date(&self, tz: &Tz) -> Date {
        self.to_local(tz).date()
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
            trigger: Trigger::Relative {
                secs: -secs_before,
                from_end: false,
            },
            action: "DISPLAY".into(),
            description: String::new(),
            extra: vec![],
        }
    }
}

/// An RDATE value. For a PERIOD value only the start is used for expansion; the
/// rest of the period is kept verbatim and written back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rdate {
    pub when: When,
    pub period_end: Option<String>,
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
    pub summary: String,
    pub description: String,
    pub location: String,
    pub rrule: Option<Rrule>,
    pub exdates: Vec<When>,
    pub rdates: Vec<Rdate>,
    /// Set on override instances of a recurring event.
    pub recurrence_id: Option<When>,
    pub alarms: Vec<Alarm>,
    /// Unknown properties (CATEGORIES, STATUS, X-*, ...), preserved.
    pub extra: Vec<Prop>,
    /// Unknown sub-components, preserved.
    pub extra_components: Vec<Component>,
    /// Parameters of modelled properties that the model does not use
    /// (`(property, name, wire value)`, e.g. `LANGUAGE` on SUMMARY), preserved.
    pub params: Vec<(String, String, String)>,
    /// Which calendar (source) the event belongs to. Not serialized; set by callers.
    pub cal: u32,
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

/// Properties whose non-model parameters are preserved.
const PARAM_PROPS: [&str; 6] = [
    "DTSTART",
    "DTEND",
    "RECURRENCE-ID",
    "SUMMARY",
    "DESCRIPTION",
    "LOCATION",
];

impl Event {
    /// New event with a fresh UID.
    pub fn new(summary: &str, start: When, end: Option<When>) -> Event {
        Event {
            uid: generate_uid(),
            dtstamp: None,
            start,
            end,
            duration: None,
            summary: summary.to_string(),
            description: String::new(),
            location: String::new(),
            rrule: None,
            exdates: vec![],
            rdates: vec![],
            recurrence_id: None,
            alarms: vec![],
            extra: vec![],
            extra_components: vec![],
            params: vec![],
            cal: 0,
        }
    }

    pub fn is_all_day(&self) -> bool {
        self.start.is_date()
    }

    /// The TZID of DTSTART (or, failing that, DTEND).
    pub fn tzid(&self) -> Option<&str> {
        self.start
            .tzid()
            .or_else(|| self.end.as_ref().and_then(|e| e.tzid()))
    }

    /// `STATUS:CANCELLED`.
    pub fn is_cancelled(&self) -> bool {
        self.extra
            .iter()
            .any(|p| p.name == "STATUS" && p.value.trim().eq_ignore_ascii_case("CANCELLED"))
    }

    /// Length in seconds (all-day events are at least one day). Between two instants
    /// it is the elapsed time; between wall times it is the wall-clock difference.
    pub fn span_secs(&self, tz: &Tz) -> i64 {
        let mut span = if let Some(e) = &self.end {
            let wall = self.start.is_wall(tz) && e.is_wall(tz) || self.start.is_date();
            if wall {
                e.to_local(tz).0 - self.start.to_local(tz).0
            } else {
                match (self.start.instant(tz), e.instant(tz)) {
                    (Some(a), Some(b)) => b.0 - a.0,
                    _ => e.to_local(tz).0 - self.start.to_local(tz).0,
                }
            }
            .max(0)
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
            if PARAM_PROPS.contains(&p.name.as_str()) {
                let skip = matches!(p.name.as_str(), "DTSTART" | "DTEND" | "RECURRENCE-ID");
                for (k, v) in &p.params {
                    if !(skip && (k == "TZID" || k == "VALUE")) {
                        ev.params.push((p.name.clone(), k.clone(), v.clone()));
                    }
                }
            }
            match p.name.as_str() {
                "UID" => uid = Some(p.value.trim().to_string()),
                "DTSTAMP" => {
                    ev.dtstamp = Ndt::parse_ical(p.value.trim()).ok().map(|x| x.0);
                }
                "DTSTART" => start = Some(parse_when(p, &p.value)?),
                "DTEND" => ev.end = Some(parse_when(p, &p.value)?),
                "DURATION" => ev.duration = Some(parse_duration(&p.value)?),
                "SUMMARY" | "DESCRIPTION" | "LOCATION" if p.value.is_empty() => {
                    ev.extra.push(p.clone())
                }
                "SUMMARY" => ev.summary = unescape_text(&p.value),
                "DESCRIPTION" => ev.description = unescape_text(&p.value),
                "LOCATION" => ev.location = unescape_text(&p.value),
                "RRULE" => match Rrule::parse(&p.value) {
                    Ok(r) if ev.rrule.is_none() => ev.rrule = Some(r),
                    _ => ev.extra.push(p.clone()),
                },
                "EXDATE" => {
                    let vals: Result<Vec<When>> = p
                        .value
                        .split(',')
                        .filter(|v| !v.trim().is_empty())
                        .map(|v| parse_when(p, v))
                        .collect();
                    match vals {
                        Ok(v) => ev.exdates.extend(v),
                        Err(_) => ev.extra.push(p.clone()),
                    }
                }
                "RDATE" => match parse_rdates(p) {
                    Some(v) => ev.rdates.extend(v),
                    None => ev.extra.push(p.clone()),
                },
                "RECURRENCE-ID" => match parse_when(p, &p.value) {
                    Ok(w) if ev.recurrence_id.is_none() => ev.recurrence_id = Some(w),
                    _ => ev.extra.push(p.clone()),
                },
                _ => ev.extra.push(p.clone()),
            }
        }
        for ch in &c.children {
            match (ch.name.as_str(), parse_alarm(ch)) {
                ("VALARM", Some(a)) => ev.alarms.push(a),
                _ => ev.extra_components.push(ch.clone()),
            }
        }
        // Canonical order (the order the properties are written in), so a re-parse is equal.
        ev.params
            .sort_by_key(|(p, _, _)| PARAM_PROPS.iter().position(|x| x == p));
        ev.uid = uid
            .filter(|u| !u.is_empty())
            .ok_or_else(|| Error::Parse("VEVENT without UID".into()))?;
        ev.start = start.ok_or_else(|| Error::Parse("VEVENT without DTSTART".into()))?;
        Ok(ev)
    }

    /// Build a property, re-attaching the preserved parameters recorded for `name`.
    fn prop(&self, mut p: Prop) -> Prop {
        for (n, k, v) in &self.params {
            if *n == p.name {
                p.params.push((k.clone(), v.clone()));
            }
        }
        p
    }

    pub fn to_component(&self) -> Component {
        let mut c = Component::new("VEVENT");
        c.props.push(Prop::new("UID", self.uid.clone()));
        if let Some(t) = self.dtstamp {
            c.props
                .push(Prop::new("DTSTAMP", format!("{}Z", t.to_ical())));
        }
        c.props.push(self.prop(when_prop("DTSTART", &self.start)));
        if let Some(e) = &self.end {
            c.props.push(self.prop(when_prop("DTEND", e)));
        } else if let Some(d) = self.duration {
            c.props.push(Prop::new("DURATION", format_duration(d)));
        }
        if let Some(r) = &self.recurrence_id {
            c.props.push(self.prop(when_prop("RECURRENCE-ID", r)));
        }
        for (k, v) in [
            ("SUMMARY", &self.summary),
            ("DESCRIPTION", &self.description),
            ("LOCATION", &self.location),
        ] {
            if !v.is_empty() {
                c.props.push(self.prop(Prop::new(k, escape_text(v))));
            }
        }
        if let Some(r) = &self.rrule {
            c.props.push(Prop::new("RRULE", r.to_value()));
        }
        for p in rdate_props(&self.rdates) {
            c.props.push(p);
        }
        for p in grouped_when_props("EXDATE", &self.exdates) {
            c.props.push(p);
        }
        for x in &self.extra {
            let empty_text = x.value.is_empty()
                && ((x.name == "SUMMARY" && !self.summary.is_empty())
                    || (x.name == "DESCRIPTION" && !self.description.is_empty())
                    || (x.name == "LOCATION" && !self.location.is_empty()));
            if !empty_text {
                c.props.push(x.clone());
            }
        }
        for a in &self.alarms {
            c.children.push(alarm_component(a));
        }
        c.children.extend(self.extra_components.iter().cloned());
        c
    }
}

/// Parse one DATE / DATE-TIME value using the VALUE and TZID parameters of `p`.
fn parse_when(p: &Prop, value: &str) -> Result<When> {
    let v = value.trim();
    if p.param("VALUE")
        .is_some_and(|x| x.eq_ignore_ascii_case("DATE"))
        || v.len() == 8
    {
        return Ok(When::Date(Date::parse_ical(v)?));
    }
    let (t, utc) = Ndt::parse_ical(v)?;
    Ok(if utc {
        When::Utc(t)
    } else {
        match p.param("TZID").filter(|z| !z.is_empty()) {
            Some(z) => When::Zoned(t, z.as_str().into()),
            None => When::Floating(t),
        }
    })
}

/// RDATE values (DATE, DATE-TIME or PERIOD); `None` if any value is malformed.
fn parse_rdates(p: &Prop) -> Option<Vec<Rdate>> {
    let mut out = Vec::new();
    for v in p.value.split(',').filter(|v| !v.trim().is_empty()) {
        let (start, end) = match v.split_once('/') {
            Some((a, b)) => (a, Some(b.to_string())),
            None => (v, None),
        };
        out.push(Rdate {
            when: parse_when(p, start).ok()?,
            period_end: end,
        });
    }
    Some(out)
}

fn when_value(w: &When) -> String {
    match w {
        When::Date(d) => d.to_ical(),
        When::Utc(t) => format!("{}Z", t.to_ical()),
        When::Floating(t) | When::Zoned(t, _) => t.to_ical(),
    }
}

fn when_prop(name: &str, w: &When) -> Prop {
    let p = Prop::new(name, when_value(w));
    match w {
        When::Date(_) => p.with_param("VALUE", "DATE"),
        When::Zoned(_, z) => p.with_param("TZID", z),
        _ => p,
    }
}

/// Same kind and zone: values can share one property line.
fn same_kind(a: &When, b: &When) -> bool {
    match (a, b) {
        (When::Date(_), When::Date(_))
        | (When::Floating(_), When::Floating(_))
        | (When::Utc(_), When::Utc(_)) => true,
        (When::Zoned(_, x), When::Zoned(_, y)) => x == y,
        _ => false,
    }
}

/// One property per run of values of the same kind (`EXDATE:a,b,c`).
fn grouped_when_props(name: &str, ws: &[When]) -> Vec<Prop> {
    let mut out: Vec<(Prop, &When)> = Vec::new();
    for w in ws {
        match out.last_mut() {
            Some((p, first)) if same_kind(first, w) => {
                p.value.push(',');
                p.value.push_str(&when_value(w));
            }
            _ => out.push((when_prop(name, w), w)),
        }
    }
    out.into_iter().map(|(p, _)| p).collect()
}

fn rdate_props(rs: &[Rdate]) -> Vec<Prop> {
    let mut out: Vec<(Prop, &When)> = Vec::new();
    for r in rs {
        let mut v = when_value(&r.when);
        let period = r.period_end.is_some();
        if let Some(e) = &r.period_end {
            v.push('/');
            v.push_str(e);
        }
        match out.last_mut() {
            Some((p, first))
                if same_kind(first, &r.when)
                    && period == p.param("VALUE").is_some_and(|x| x == "PERIOD") =>
            {
                p.value.push(',');
                p.value.push_str(&v);
            }
            _ => {
                let mut p = when_prop("RDATE", &r.when);
                p.value = v;
                if period {
                    p.params.retain(|(k, _)| k != "VALUE");
                    p = p.with_param("VALUE", "PERIOD");
                }
                out.push((p, &r.when));
            }
        }
    }
    out.into_iter().map(|(p, _)| p).collect()
}

fn parse_alarm(c: &Component) -> Option<Alarm> {
    let mut trigger = None;
    let mut a = Alarm {
        trigger: Trigger::Relative {
            secs: 0,
            from_end: false,
        },
        action: "DISPLAY".into(),
        description: String::new(),
        extra: vec![],
    };
    for p in &c.props {
        match p.name.as_str() {
            "TRIGGER" => {
                let abs = p
                    .param("VALUE")
                    .is_some_and(|v| v.eq_ignore_ascii_case("DATE-TIME"));
                trigger = if abs {
                    Ndt::parse_ical(p.value.trim())
                        .ok()
                        .map(|x| Trigger::Absolute(x.0))
                } else {
                    parse_duration(&p.value).ok().map(|secs| Trigger::Relative {
                        secs,
                        from_end: p
                            .param("RELATED")
                            .is_some_and(|v| v.eq_ignore_ascii_case("END")),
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
        Trigger::Absolute(t) => {
            Prop::new("TRIGGER", format!("{}Z", t.to_ical())).with_param("VALUE", "DATE-TIME")
        }
    });
    if !a.description.is_empty() {
        c.props
            .push(Prop::new("DESCRIPTION", escape_text(&a.description)));
    }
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
            props: vec![
                Prop::new("VERSION", "2.0"),
                Prop::new("PRODID", "-//rosie//calendar//EN"),
            ],
            items: vec![],
        }
    }

    pub fn parse(text: &str) -> Result<Calendar> {
        Calendar::from_components(parse_components(text)?)
    }

    /// Parse raw file bytes (lines are unfolded before UTF-8 decoding, a BOM is dropped).
    pub fn parse_bytes(data: &[u8]) -> Result<Calendar> {
        Calendar::from_components(parse_components_bytes(data)?)
    }

    fn from_components(tops: Vec<Component>) -> Result<Calendar> {
        let mut cal = Calendar {
            props: vec![],
            items: vec![],
        };
        let mut first = true;
        for top in tops {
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

    /// Register the file's VTIMEZONE components with `tz` so TZIDs they define resolve.
    pub fn register_timezones(&self, tz: &Tz) {
        for it in &self.items {
            if let Item::Other(c) = it {
                if c.name == "VTIMEZONE" {
                    tz.register_vtimezone(c);
                }
            }
        }
    }

    fn has_vtimezone(&self, tzid: &str) -> bool {
        let want = crate::tz::normalize_tzid(tzid);
        self.items.iter().any(|it| {
            matches!(it, Item::Other(c) if c.name == "VTIMEZONE"
                && c.prop("TZID").is_some_and(|p| crate::tz::normalize_tzid(&p.value) == want))
        })
    }

    /// Make sure the file defines `tzid` as a VTIMEZONE, generating one from the
    /// zone's POSIX rule when it is a known IANA zone (see `Tz::vtimezone_for`).
    /// Returns true when a component was added.
    pub fn ensure_vtimezone(&mut self, tz: &Tz, tzid: &str) -> bool {
        if self.has_vtimezone(tzid) {
            return false;
        }
        let Some(c) = tz.vtimezone_for(tzid) else {
            return false;
        };
        let at = self
            .items
            .iter()
            .position(|i| matches!(i, Item::Event(_)))
            .unwrap_or(self.items.len());
        self.items.insert(at, Item::Other(c));
        true
    }

    /// `ensure_vtimezone` for every TZID used by the file's events.
    pub fn ensure_timezones(&mut self, tz: &Tz) {
        let mut ids: Vec<String> = Vec::new();
        for e in self.events() {
            let all = [Some(&e.start), e.end.as_ref(), e.recurrence_id.as_ref()];
            for w in all
                .into_iter()
                .flatten()
                .chain(e.exdates.iter())
                .chain(e.rdates.iter().map(|r| &r.when))
            {
                if let Some(z) = w.tzid() {
                    if !ids.iter().any(|i| i == z) {
                        ids.push(z.to_string());
                    }
                }
            }
        }
        for z in ids {
            self.ensure_vtimezone(tz, &z);
        }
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
        assert_eq!(e.tzid(), Some("Europe/Paris"));
        assert!(matches!(e.start, When::Zoned(..)));
        assert_eq!(e.rrule.as_ref().unwrap().freq, Freq::Weekly);
        assert_eq!(e.exdates.len(), 1);
        assert_eq!(e.alarms.len(), 1);
        assert_eq!(
            e.alarms[0].trigger,
            Trigger::Relative {
                secs: -600,
                from_end: false
            }
        );
        assert_eq!(e.alarms[0].extra.len(), 1);
        assert_eq!(e.extra.len(), 2); // CATEGORIES, X-CUSTOM
        assert_eq!(e.span_secs(&Tz::fixed(0)), 3600);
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
        assert_eq!(e.span_secs(&Tz::fixed(0)), 86400);
        assert_eq!(cal.events().count(), 1);
        assert_eq!(cal.items.len(), 2); // bad VEVENT kept as Other
        assert!(cal.to_ics().contains("no uid"));
    }

    #[test]
    fn utc_to_local() {
        let (t, _) = Ndt::parse_ical("20261209T233000Z").unwrap();
        let w = When::Utc(t);
        assert_eq!(w.local_date(&Tz::fixed(3600)), Date::ymd(2026, 12, 10));
        assert_eq!(w.local_date(&Tz::fixed(0)), Date::ymd(2026, 12, 9));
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
        assert_eq!(e.span_secs(&Tz::fixed(0)), 5400);
        assert!(e.to_component().props.iter().any(|p| p.name == "DURATION"));
        assert_ne!(generate_uid(), generate_uid());
    }
}
