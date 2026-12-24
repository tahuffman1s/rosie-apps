//! Time zones for the calendar: the device zone plus a resolver for event `TZID`s.
//!
//! A [`Tz`] is built once (device zone from `<data>/../../timezone`, or a fixed
//! offset) and passed by reference everywhere. It answers three questions:
//!
//! - UTC instant -> device-local wall time (`utc_to_local`),
//! - wall time in an event's zone -> UTC (`wall_to_utc`), with the RFC 5545 rules:
//!   a wall time that does not exist (DST gap) moves forward by the gap, an
//!   ambiguous one (DST overlap) takes the first (earlier) occurrence,
//! - device-local wall time -> a [`When`] in a given TZID, for saving edits
//!   (`when_for_local`).
//!
//! # TZID resolution order
//!
//! 1. An IANA name, via the platform's `tz` module: a TZif file under
//!    `/usr/share/zoneinfo` when the device has one, else the embedded table of
//!    canonical zones. Prefixes such as `/mozilla.org/20050126_1/` or
//!    `/freeassociation.sourceforge.net/Tzfile/` and surrounding quotes are stripped;
//!    a few common aliases (`US/Eastern`, `Asia/Calcutta`, `Etc/UTC`, ...) are known.
//! 2. A `VTIMEZONE` registered from a loaded file (`register_vtimezone`): the
//!    STANDARD/DAYLIGHT observance in force for the instant, built from
//!    TZOFFSETFROM/TZOFFSETTO, DTSTART, a yearly RRULE and RDATEs.
//! 3. A built-in map of Windows zone names (Outlook/Exchange) to IANA zones.
//! 4. Otherwise the TZID is unresolvable and the time is treated as floating
//!    device-local wall time.
//!
//! Resolutions are cached.
//!
//! # Limits
//!
//! The embedded table holds today's POSIX rule for each zone only: a date before a
//! rule change (e.g. the US 2007 DST extension) is evaluated with today's rule. This
//! is the stated choice: the device tz database if present, else embedded rules.
//! VTIMEZONE observances are expanded for 1900..2300 and repeated by 400-year cycles
//! after that.

use crate::civil::{days_from_civil, Date, Ndt, Weekday};
use crate::ical::{Component, Prop};
use crate::rrule::Rrule;
use rosie_app::rosie_platform::tz as plat;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Seconds in 400 Gregorian years (a whole number of weeks).
const CYCLE_SECS: i64 = 146_097 * 86_400;

/// The rules of one time zone.
#[derive(Clone, Debug)]
pub enum Zone {
    Fixed(i32),
    Posix(plat::Rule),
    Tzif(plat::Tzif),
    Vtz(VtzRules),
}

/// Offsets derived from the observances of a VTIMEZONE.
#[derive(Clone, Debug)]
pub struct VtzRules {
    initial: i32,
    /// (UTC instant, offset in force from then on), sorted.
    transitions: Vec<(i64, i32)>,
}

impl VtzRules {
    fn at(&self, utc: i64) -> i32 {
        let horizon = days_from_civil(2300, 1, 1) * 86_400;
        let utc = if utc >= horizon {
            utc - ((utc - horizon) / CYCLE_SECS + 1) * CYCLE_SECS
        } else {
            utc
        };
        let i = self.transitions.partition_point(|t| t.0 <= utc);
        if i == 0 {
            self.initial
        } else {
            self.transitions[i - 1].1
        }
    }
}

impl Zone {
    /// Offset east of UTC, in seconds, at a UTC instant.
    pub fn offset_at(&self, utc: i64) -> i32 {
        match self {
            Zone::Fixed(o) => *o,
            Zone::Posix(r) => r.offset(utc),
            Zone::Tzif(t) => t.at(utc).0,
            Zone::Vtz(v) => v.at(utc),
        }
    }

    /// UTC instant -> wall time in this zone.
    pub fn utc_to_wall(&self, utc: Ndt) -> Ndt {
        Ndt(utc.0 + self.offset_at(utc.0) as i64)
    }

    /// Wall time in this zone -> UTC (RFC 5545: gap moves forward, overlap takes the
    /// first occurrence).
    pub fn wall_to_utc(&self, wall: Ndt) -> Ndt {
        if let Zone::Fixed(o) = self {
            return Ndt(wall.0 - *o as i64);
        }
        let before = self.offset_at(wall.0 - 86_400);
        let after = self.offset_at(wall.0 + 86_400);
        let valid = |c: i32| self.offset_at(wall.0 - c as i64) == c;
        let cands = [before, after];
        let best = cands.iter().copied().filter(|c| valid(*c)).max();
        // No valid offset: the wall time is in a gap; use the offset before it.
        Ndt(wall.0 - best.unwrap_or(before) as i64)
    }
}

#[derive(Debug, Default)]
struct State {
    vtz: HashMap<String, Arc<Zone>>,
    cache: HashMap<String, Option<Arc<Zone>>>,
}

/// The device zone and TZID resolver. Cheap to share by reference; resolutions are
/// cached behind a mutex.
#[derive(Debug)]
pub struct Tz {
    device: Arc<Zone>,
    device_name: Option<String>,
    zoneinfo: Option<PathBuf>,
    state: Mutex<State>,
}

impl Tz {
    /// A fixed UTC offset as the device zone (tests, the sim, no zone chosen).
    pub fn fixed(secs: i32) -> Tz {
        Tz {
            device: Arc::new(Zone::Fixed(secs)),
            device_name: None,
            zoneinfo: plat::system_dir().map(Path::to_path_buf),
            state: Mutex::default(),
        }
    }

    /// Device zone from an IANA name; `None` when the name is unknown.
    pub fn iana(name: &str) -> Option<Tz> {
        Tz::iana_in(name, plat::system_dir())
    }

    /// Like `iana`, with an explicit zoneinfo directory (`None` = embedded table only).
    pub fn iana_in(name: &str, zoneinfo: Option<&Path>) -> Option<Tz> {
        let mut tz = Tz::fixed(0);
        tz.zoneinfo = zoneinfo.map(Path::to_path_buf);
        let zone = tz.iana_zone(&normalize_tzid(name))?;
        tz.device = zone;
        tz.device_name = Some(normalize_tzid(name));
        Some(tz)
    }

    /// Device zone named in `<data>/../../timezone` (what Rosie writes), else a fixed
    /// offset of `fallback_off` seconds.
    pub fn from_data_dir(data: &Path, fallback_off: i32) -> Tz {
        let mut tz = Tz::fixed(fallback_off);
        tz.set_device(read_zone_name(data).as_deref(), fallback_off);
        tz
    }

    /// Change the device zone (keeps registered VTIMEZONEs): `name` when it is a
    /// known IANA zone, else a fixed `fallback_off`. Returns true if anything changed.
    pub fn set_device(&mut self, name: Option<&str>, fallback_off: i32) -> bool {
        let named = name.map(normalize_tzid).filter(|n| !n.is_empty());
        if let Some(n) = &named {
            if self.device_name.as_deref() == Some(n.as_str()) {
                return false;
            }
            if let Some(z) = self.iana_zone(n) {
                self.device = z;
                self.device_name = Some(n.clone());
                return true;
            }
        }
        if self.device_name.is_none() && matches!(*self.device, Zone::Fixed(o) if o == fallback_off)
        {
            return false;
        }
        self.device = Arc::new(Zone::Fixed(fallback_off));
        self.device_name = None;
        true
    }

    /// IANA name of the device zone, when it has one.
    pub fn device_name(&self) -> Option<&str> {
        self.device_name.as_deref()
    }

    /// Device offset east of UTC at a UTC instant.
    pub fn device_offset(&self, utc: i64) -> i32 {
        self.device.offset_at(utc)
    }

    /// UTC -> device-local wall time.
    pub fn utc_to_local(&self, utc: Ndt) -> Ndt {
        self.device.utc_to_wall(utc)
    }

    /// Device-local wall time -> UTC.
    pub fn local_to_utc(&self, local: Ndt) -> Ndt {
        self.device.wall_to_utc(local)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Resolve a TZID (see the module docs for the order); `None` = floating.
    pub fn zone(&self, tzid: &str) -> Option<Arc<Zone>> {
        if let Some(hit) = self.lock().cache.get(tzid) {
            return hit.clone();
        }
        let norm = normalize_tzid(tzid);
        let found = self
            .iana_zone(&norm)
            .or_else(|| self.lock().vtz.get(&norm).cloned())
            .or_else(|| windows_to_iana(&norm).and_then(|n| self.iana_zone(n)));
        self.lock().cache.insert(tzid.to_string(), found.clone());
        found
    }

    /// Whether the TZID resolves to a zone (false = shown as floating local time).
    pub fn is_known(&self, tzid: &str) -> bool {
        self.zone(tzid).is_some()
    }

    /// Wall time in `tzid` -> UTC; `None` for an unresolvable TZID.
    pub fn wall_to_utc(&self, tzid: &str, wall: Ndt) -> Option<Ndt> {
        self.zone(tzid).map(|z| z.wall_to_utc(wall))
    }

    /// UTC -> wall time in `tzid`; `None` for an unresolvable TZID.
    pub fn utc_to_wall(&self, tzid: &str, utc: Ndt) -> Option<Ndt> {
        self.zone(tzid).map(|z| z.utc_to_wall(utc))
    }

    /// Register the observances of a VTIMEZONE component under its TZID.
    /// Returns false when it has no usable observance.
    pub fn register_vtimezone(&self, c: &Component) -> bool {
        let Some(id) = c.prop("TZID").map(|p| normalize_tzid(&p.value)) else {
            return false;
        };
        let Some(rules) = build_vtz(c) else {
            return false;
        };
        let mut st = self.lock();
        st.vtz.insert(id, Arc::new(Zone::Vtz(rules)));
        st.cache.clear();
        true
    }

    /// Device-local wall time -> a `When` for saving.
    ///
    /// - `preferred_tzid` (the event's existing zone): the time is converted into
    ///   that zone; if it is unresolvable the local wall time is kept under that name.
    /// - no preference and the device zone is a known IANA zone: `Zoned` in it.
    /// - otherwise a non-recurring event is written in UTC and a recurring one
    ///   floating (a fixed offset would drift over DST changes).
    pub fn when_for_local(
        &self,
        local: Ndt,
        preferred_tzid: Option<&str>,
        recurring: bool,
    ) -> When {
        if let Some(id) = preferred_tzid {
            return match self.zone(id) {
                Some(z) => When::Zoned(z.utc_to_wall(self.local_to_utc(local)), id.into()),
                None => When::Zoned(local, id.into()),
            };
        }
        if let Some(name) = &self.device_name {
            return When::Zoned(local, name.as_str().into());
        }
        if recurring {
            When::Floating(local)
        } else {
            When::Utc(self.local_to_utc(local))
        }
    }

    /// A VTIMEZONE component for an IANA zone, generated from its POSIX rule in the
    /// embedded table (one STANDARD and one DAYLIGHT with a yearly RRULE, or just
    /// STANDARD without DST). `None` when the name has no table entry.
    pub fn vtimezone_for(&self, tzid: &str) -> Option<Component> {
        let canon = canonical_name(&normalize_tzid(tzid))?;
        let rule = plat::rule_of(canon)?;
        vtimezone_from_posix(tzid, rule)
    }

    fn iana_zone(&self, name: &str) -> Option<Arc<Zone>> {
        if name.eq_ignore_ascii_case("UTC")
            || name.eq_ignore_ascii_case("GMT")
            || name.eq_ignore_ascii_case("Etc/UTC")
            || name.eq_ignore_ascii_case("Etc/GMT")
            || name == "Z"
        {
            return Some(Arc::new(Zone::Fixed(0)));
        }
        let canon = canonical_name(name);
        if let Some(dir) = &self.zoneinfo {
            for cand in [Some(name), canon].into_iter().flatten() {
                if safe_zone_path(cand) {
                    if let Some(t) = plat::Tzif::load(&dir.join(cand)) {
                        return Some(Arc::new(Zone::Tzif(t)));
                    }
                }
            }
        }
        let rule = plat::Rule::parse(plat::rule_of(canon?)?)?;
        Some(Arc::new(Zone::Posix(rule)))
    }
}

use crate::event::When;

/// Where Rosie keeps the chosen zone: `<data>/../../timezone`.
pub fn zone_file(data: &Path) -> Option<PathBuf> {
    Some(data.parent()?.parent()?.join("timezone"))
}

/// The IANA name in the timezone file, if the file exists and is not empty.
pub fn read_zone_name(data: &Path) -> Option<String> {
    let text = std::fs::read_to_string(zone_file(data)?).ok()?;
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_string())
}

fn safe_zone_path(n: &str) -> bool {
    !n.is_empty()
        && !n.starts_with('/')
        && !n.contains("..")
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'+'))
}

/// Canonical (table) spelling of an IANA name or alias.
fn canonical_name(name: &str) -> Option<&'static str> {
    const ALIASES: &[(&str, &str)] = &[
        ("US/Eastern", "America/New_York"),
        ("US/Central", "America/Chicago"),
        ("US/Mountain", "America/Denver"),
        ("US/Pacific", "America/Los_Angeles"),
        ("US/Alaska", "America/Anchorage"),
        ("US/Hawaii", "Pacific/Honolulu"),
        ("US/Arizona", "America/Phoenix"),
        ("America/Indianapolis", "America/Indiana/Indianapolis"),
        ("America/Buenos_Aires", "America/Argentina/Buenos_Aires"),
        ("Asia/Calcutta", "Asia/Kolkata"),
        ("Asia/Katmandu", "Asia/Kathmandu"),
        ("Asia/Saigon", "Asia/Ho_Chi_Minh"),
        ("Asia/Rangoon", "Asia/Yangon"),
        ("Europe/Kiev", "Europe/Kyiv"),
        ("Canada/Eastern", "America/Toronto"),
        ("Canada/Pacific", "America/Vancouver"),
        ("Australia/Canberra", "Australia/Sydney"),
        ("Atlantic/Faeroe", "Atlantic/Faroe"),
    ];
    let find = |n: &str| {
        plat::zones()
            .iter()
            .find(|(z, _)| z.eq_ignore_ascii_case(n))
            .map(|(z, _)| *z)
    };
    if let Some(z) = find(name) {
        return Some(z);
    }
    let (_, target) = ALIASES.iter().find(|(a, _)| a.eq_ignore_ascii_case(name))?;
    find(target)
}

/// Strip quotes, whitespace and tz-database path prefixes from a TZID.
///
/// `/mozilla.org/20050126_1/Europe/Berlin` -> `Europe/Berlin`. For a name starting
/// with `/` the longest suffix that is a known zone wins; unknown ones are returned
/// without the leading slash.
pub fn normalize_tzid(raw: &str) -> String {
    let t = raw.trim().trim_matches('"').trim();
    if !t.starts_with('/') {
        return t.to_string();
    }
    let t = t.trim_start_matches('/');
    let mut start = 0;
    loop {
        let s = &t[start..];
        if canonical_name(s).is_some() {
            return s.to_string();
        }
        match s.find('/') {
            Some(i) => start += i + 1,
            None => return t.to_string(),
        }
    }
}

/// Common Windows (Outlook/Exchange) zone names and a matching IANA zone.
pub const WINDOWS_ZONES: &[(&str, &str)] = &[
    ("UTC", "UTC"),
    ("GMT Standard Time", "Europe/London"),
    ("Greenwich Standard Time", "Atlantic/Reykjavik"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("Romance Standard Time", "Europe/Paris"),
    ("E. Europe Standard Time", "Europe/Chisinau"),
    ("FLE Standard Time", "Europe/Kyiv"),
    ("GTB Standard Time", "Europe/Bucharest"),
    ("Russian Standard Time", "Europe/Moscow"),
    ("Turkey Standard Time", "Europe/Istanbul"),
    ("Israel Standard Time", "Asia/Jerusalem"),
    ("Egypt Standard Time", "Africa/Cairo"),
    ("South Africa Standard Time", "Africa/Johannesburg"),
    ("W. Central Africa Standard Time", "Africa/Lagos"),
    ("E. Africa Standard Time", "Africa/Nairobi"),
    ("Arab Standard Time", "Asia/Riyadh"),
    ("Arabian Standard Time", "Asia/Dubai"),
    ("Pakistan Standard Time", "Asia/Karachi"),
    ("India Standard Time", "Asia/Kolkata"),
    ("SE Asia Standard Time", "Asia/Bangkok"),
    ("China Standard Time", "Asia/Shanghai"),
    ("Singapore Standard Time", "Asia/Singapore"),
    ("Taipei Standard Time", "Asia/Taipei"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("Korea Standard Time", "Asia/Seoul"),
    ("W. Australia Standard Time", "Australia/Perth"),
    ("AUS Central Standard Time", "Australia/Darwin"),
    ("Cen. Australia Standard Time", "Australia/Adelaide"),
    ("E. Australia Standard Time", "Australia/Brisbane"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
    ("Tasmania Standard Time", "Australia/Hobart"),
    ("New Zealand Standard Time", "Pacific/Auckland"),
    ("Hawaiian Standard Time", "Pacific/Honolulu"),
    ("Alaskan Standard Time", "America/Anchorage"),
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("US Mountain Standard Time", "America/Phoenix"),
    ("Mountain Standard Time", "America/Denver"),
    ("Central Standard Time", "America/Chicago"),
    ("Canada Central Standard Time", "America/Regina"),
    ("Central America Standard Time", "America/Guatemala"),
    ("Mexico Standard Time", "America/Mexico_City"),
    ("Eastern Standard Time", "America/New_York"),
    ("US Eastern Standard Time", "America/Indiana/Indianapolis"),
    ("SA Pacific Standard Time", "America/Bogota"),
    ("Atlantic Standard Time", "America/Halifax"),
    ("Newfoundland Standard Time", "America/St_Johns"),
    ("E. South America Standard Time", "America/Sao_Paulo"),
    ("Argentina Standard Time", "America/Argentina/Buenos_Aires"),
];

fn windows_to_iana(name: &str) -> Option<&'static str> {
    WINDOWS_ZONES
        .iter()
        .find(|(w, _)| w.eq_ignore_ascii_case(name))
        .map(|(_, i)| *i)
}

// ------------------------------------------------------------ VTIMEZONE -> rules

/// `+0100`, `-0330`, `+013000` -> seconds.
fn parse_utc_offset(s: &str) -> Option<i32> {
    let s = s.trim();
    let (sign, d) = match s.as_bytes().first()? {
        b'-' => (-1, &s[1..]),
        b'+' => (1, &s[1..]),
        _ => (1, s),
    };
    if !(d.len() == 4 || d.len() == 6) || !d.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = |i: usize| d[i..i + 2].parse::<i32>().ok();
    let secs = n(0)? * 3600 + n(2)? * 60 + if d.len() == 6 { n(4)? } else { 0 };
    Some(sign * secs)
}

fn format_utc_offset(secs: i32) -> String {
    let a = secs.abs();
    let sign = if secs < 0 { '-' } else { '+' };
    if a % 60 == 0 {
        format!("{sign}{:02}{:02}", a / 3600, a % 3600 / 60)
    } else {
        format!("{sign}{:02}{:02}{:02}", a / 3600, a % 3600 / 60, a % 60)
    }
}

fn parse_floating(p: &Prop) -> Option<Ndt> {
    Ndt::parse_ical(p.value.trim()).ok().map(|x| x.0)
}

/// Onset instants (UTC, new offset) of one STANDARD/DAYLIGHT observance.
fn observance_onsets(o: &Component, out: &mut Vec<(i64, i32)>) -> Option<(i64, i32)> {
    let from = parse_utc_offset(&o.prop("TZOFFSETFROM")?.value)?;
    let to = parse_utc_offset(&o.prop("TZOFFSETTO")?.value)?;
    let start = parse_floating(o.prop("DTSTART")?)?;
    let first_utc = start.0 - from as i64;
    out.push((first_utc, to));
    for p in o.props.iter().filter(|p| p.name == "RDATE") {
        for v in p.value.split(',') {
            let v = v.split('/').next().unwrap_or("");
            if let Ok((t, _)) = Ndt::parse_ical(v.trim()) {
                out.push((t.0 - from as i64, to));
            }
        }
    }
    if let Some(Ok(rule)) = o.prop("RRULE").map(|p| Rrule::parse(&p.value)) {
        let until = rule.until.as_ref().map(|u| match u {
            When::Date(d) => d.add_days(1).midnight().0,
            When::Utc(t) => t.0 + 1,
            When::Floating(t) => t.0 - from as i64 + 1,
            When::Zoned(t, _) => t.0 - from as i64 + 1,
        });
        let sd = start.date();
        let tod = start.secs_of_day();
        let end_year = 2300;
        let mut k = 0;
        if rule.count.is_none() {
            k = rule.period_floor(sd, Date::ymd(sd.year.max(1900), 1, 1));
        }
        let mut n = 0u32;
        let mut guard = 0;
        'walk: while guard < 4000 {
            guard += 1;
            let dates = rule.period_dates(sd, k);
            if let Some(d) = dates.first() {
                if d.year > end_year {
                    break;
                }
            } else if (sd.year as i64) + k * rule.interval as i64 > end_year as i64 {
                break;
            }
            for d in dates {
                if d < sd {
                    continue;
                }
                n += 1;
                if rule.count.is_some_and(|c| n > c) {
                    break 'walk;
                }
                let utc = d.days() * 86_400 + tod - from as i64;
                if until.is_some_and(|u| utc >= u) {
                    break 'walk;
                }
                out.push((utc, to));
            }
            k += 1;
        }
    }
    Some((first_utc, from))
}

fn build_vtz(c: &Component) -> Option<VtzRules> {
    let mut transitions = Vec::new();
    let mut earliest: Option<(i64, i32)> = None;
    for o in c
        .children
        .iter()
        .filter(|o| o.name == "STANDARD" || o.name == "DAYLIGHT")
    {
        if let Some((first, from)) = observance_onsets(o, &mut transitions) {
            if earliest.is_none_or(|(t, _)| first < t) {
                earliest = Some((first, from));
            }
        }
    }
    let (_, initial) = earliest?;
    transitions.sort();
    transitions.dedup_by_key(|t| t.0);
    Some(VtzRules {
        initial,
        transitions,
    })
}

// ------------------------------------------------------------ POSIX -> VTIMEZONE

/// `M<month>.<week>.<day>[/time]` -> (month, week, weekday 0=Sunday, seconds).
fn parse_m_change(s: &str) -> Option<(u32, u32, u32, i64)> {
    let rest = s.strip_prefix('M')?;
    let (spec, time) = match rest.split_once('/') {
        Some((a, t)) => (a, Some(t)),
        None => (rest, None),
    };
    let mut it = spec.split('.');
    let m: u32 = it.next()?.parse().ok()?;
    let w: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=12).contains(&m) || !(1..=5).contains(&w) || d > 6 {
        return None;
    }
    let secs = match time {
        None => 7200,
        Some(t) => {
            let (neg, t) = match t.strip_prefix('-') {
                Some(r) => (true, r),
                None => (false, t.strip_prefix('+').unwrap_or(t)),
            };
            let mut parts = t.split(':');
            let h: i64 = parts.next()?.parse().ok()?;
            let mi: i64 = parts.next().map(|x| x.parse().ok()).unwrap_or(Some(0))?;
            let s: i64 = parts.next().map(|x| x.parse().ok()).unwrap_or(Some(0))?;
            let v = h * 3600 + mi * 60 + s;
            if neg {
                -v
            } else {
                v
            }
        }
    };
    Some((m, w, d, secs))
}

/// First date in 1970 matching (month, week, weekday) for a DTSTART.
fn sample_date(m: u32, w: u32, d: u32) -> Date {
    let wd = Weekday::from_index((d as i64 + 6) % 7); // POSIX 0 = Sunday
    let dim = crate::civil::days_in_month(1970, m as u8);
    let date = if w == 5 {
        (1..=dim)
            .rev()
            .map(|x| Date::ymd(1970, m as u8, x))
            .find(|x| x.weekday() == wd)
    } else {
        (1..=dim)
            .map(|x| Date::ymd(1970, m as u8, x))
            .filter(|x| x.weekday() == wd)
            .nth(w as usize - 1)
    };
    date.unwrap_or(Date::ymd(1970, m as u8, 1))
}

fn observance(
    kind: &str,
    from: i32,
    to: i32,
    name: &str,
    start: Ndt,
    rrule: Option<String>,
) -> Component {
    let mut c = Component::new(kind);
    c.props
        .push(Prop::new("TZOFFSETFROM", format_utc_offset(from)));
    c.props.push(Prop::new("TZOFFSETTO", format_utc_offset(to)));
    c.props.push(Prop::new("TZNAME", name));
    c.props.push(Prop::new("DTSTART", start.to_ical()));
    if let Some(r) = rrule {
        c.props.push(Prop::new("RRULE", r));
    }
    c
}

/// VTIMEZONE for `tzid` from a POSIX TZ rule such as `CET-1CEST,M3.5.0,M10.5.0/3`.
/// Rules this cannot express (Julian days, times outside a day) yield a STANDARD
/// observance with the standard offset only.
pub fn vtimezone_from_posix(tzid: &str, rule: &str) -> Option<Component> {
    let parsed = plat::Rule::parse(rule)?;
    let mut c = Component::new("VTIMEZONE");
    c.props.push(Prop::new("TZID", tzid));
    let epoch = Date::ymd(1970, 1, 1).midnight();
    let std_only = |c: &mut Component| {
        c.children.push(observance(
            "STANDARD",
            parsed.std_off,
            parsed.std_off,
            &parsed.std_name,
            epoch,
            None,
        ));
    };
    let Some(dst) = &parsed.dst else {
        std_only(&mut c);
        return Some(c);
    };
    let changes = rule.split_once(',').and_then(|(_, r)| r.split_once(','));
    let parsed_changes = changes.and_then(|(a, b)| Some((parse_m_change(a)?, parse_m_change(b)?)));
    let Some(((sm, sw, sd, st), (em, ew, ed, et))) = parsed_changes else {
        std_only(&mut c);
        return Some(c);
    };
    if !(0..86_400).contains(&st) || !(0..86_400).contains(&et) {
        std_only(&mut c);
        return Some(c);
    }
    let by = |m: u32, w: u32, d: u32| {
        let wd = Weekday::from_index((d as i64 + 6) % 7).ical();
        format!(
            "FREQ=YEARLY;BYMONTH={m};BYDAY={}{wd}",
            if w == 5 { -1 } else { w as i32 }
        )
    };
    let at = |m, w, d, secs: i64| Ndt(sample_date(m, w, d).midnight().0 + secs);
    c.children.push(observance(
        "DAYLIGHT",
        parsed.std_off,
        dst.off,
        &dst.name,
        at(sm, sw, sd, st),
        Some(by(sm, sw, sd)),
    ));
    c.children.push(observance(
        "STANDARD",
        dst.off,
        parsed.std_off,
        &parsed.std_name,
        at(em, ew, ed, et),
        Some(by(em, ew, ed)),
    ));
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(y: i32, m: u8, d: u8, h: u32, mi: u32) -> Ndt {
        Ndt::from_parts(Date::ymd(y, m, d), h, mi, 0)
    }
    fn paris() -> Tz {
        Tz::iana_in("Europe/Paris", None).unwrap()
    }
    fn ny() -> Tz {
        Tz::iana_in("America/New_York", None).unwrap()
    }

    #[test]
    fn device_zone_conversions() {
        let tz = paris();
        assert_eq!(tz.device_name(), Some("Europe/Paris"));
        assert_eq!(
            tz.utc_to_local(utc(2026, 1, 15, 12, 0)),
            utc(2026, 1, 15, 13, 0)
        );
        assert_eq!(
            tz.utc_to_local(utc(2026, 7, 15, 12, 0)),
            utc(2026, 7, 15, 14, 0)
        );
        assert_eq!(
            Tz::fixed(3600).utc_to_local(utc(2026, 7, 15, 12, 0)),
            utc(2026, 7, 15, 13, 0)
        );
        assert!(Tz::iana_in("Nowhere/Land", None).is_none());
    }

    #[test]
    fn gap_and_overlap_rules() {
        let tz = ny();
        // 2026-03-08 02:30 does not exist: 02:30 EST = 07:30Z = 03:30 EDT.
        assert_eq!(
            tz.wall_to_utc("America/New_York", utc(2026, 3, 8, 2, 30))
                .unwrap(),
            utc(2026, 3, 8, 7, 30)
        );
        assert_eq!(
            tz.local_to_utc(utc(2026, 3, 8, 2, 30)),
            utc(2026, 3, 8, 7, 30)
        );
        // 2026-11-01 01:30 happens twice: the first one is EDT (05:30Z).
        assert_eq!(
            tz.local_to_utc(utc(2026, 11, 1, 1, 30)),
            utc(2026, 11, 1, 5, 30)
        );
        // ordinary times
        assert_eq!(
            tz.local_to_utc(utc(2026, 1, 5, 9, 0)),
            utc(2026, 1, 5, 14, 0)
        );
        assert_eq!(
            tz.local_to_utc(utc(2026, 11, 1, 3, 0)),
            utc(2026, 11, 1, 8, 0)
        );
        assert_eq!(
            tz.local_to_utc(utc(2026, 3, 8, 3, 0)),
            utc(2026, 3, 8, 7, 0)
        );
    }

    #[test]
    fn tzid_normalization_and_aliases() {
        let tz = Tz::fixed(0);
        assert_eq!(normalize_tzid("\"Europe/Berlin\""), "Europe/Berlin");
        assert_eq!(
            normalize_tzid("/mozilla.org/20050126_1/Europe/Berlin"),
            "Europe/Berlin"
        );
        assert_eq!(
            normalize_tzid(
                "/freeassociation.sourceforge.net/Tzfile/America/Argentina/Buenos_Aires"
            ),
            "America/Argentina/Buenos_Aires"
        );
        for id in [
            "/mozilla.org/20050126_1/Europe/Berlin",
            "US/Eastern",
            "europe/paris",
            "Asia/Calcutta",
            "Etc/UTC",
            "W. Europe Standard Time",
            "UTC",
        ] {
            assert!(tz.is_known(id), "{id}");
        }
        assert!(!tz.is_known("Mars/Olympus"));
        assert!(!tz.is_known("(UTC+01:00) Somewhere"));
    }

    #[test]
    fn windows_names_all_resolve() {
        let tz = Tz::fixed(0);
        for (w, i) in WINDOWS_ZONES {
            assert!(tz.is_known(w), "{w}");
            assert!(tz.is_known(i), "{i}");
        }
        assert!(WINDOWS_ZONES.len() >= 40);
        let z = tz.zone("Pacific Standard Time").unwrap();
        assert_eq!(z.offset_at(utc(2026, 7, 1, 12, 0).0), -7 * 3600);
        assert_eq!(z.offset_at(utc(2026, 1, 1, 12, 0).0), -8 * 3600);
    }

    #[test]
    fn zone_file_next_to_app_data() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("apps/eros.calendar");
        std::fs::create_dir_all(&data).unwrap();
        assert_eq!(read_zone_name(&data), None);
        assert_eq!(Tz::from_data_dir(&data, 7200).device_offset(0), 7200);
        std::fs::write(root.path().join("timezone"), "Europe/Paris\n").unwrap();
        assert_eq!(read_zone_name(&data).as_deref(), Some("Europe/Paris"));
        let tz = Tz::from_data_dir(&data, 0);
        assert_eq!(tz.device_name(), Some("Europe/Paris"));
        std::fs::write(root.path().join("timezone"), "Bogus/Zone\n").unwrap();
        assert_eq!(Tz::from_data_dir(&data, 1800).device_name(), None);
        // set_device keeps registrations and reports changes
        let mut tz = Tz::fixed(0);
        assert!(!tz.set_device(None, 0));
        assert!(tz.set_device(Some("America/New_York"), 0));
        assert!(!tz.set_device(Some("America/New_York"), 0));
        assert!(tz.set_device(None, 3600));
        assert!(!tz.set_device(None, 3600));
    }

    const VTZ: &str = "BEGIN:VTIMEZONE\nTZID:Custom Paris\nBEGIN:STANDARD\nDTSTART:19701025T030000\nTZOFFSETFROM:+0200\nTZOFFSETTO:+0100\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=10\nEND:STANDARD\nBEGIN:DAYLIGHT\nDTSTART:19700329T020000\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0200\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=3\nEND:DAYLIGHT\nEND:VTIMEZONE\n";

    #[test]
    fn vtimezone_registration() {
        let tz = Tz::fixed(0);
        assert!(!tz.is_known("Custom Paris"));
        let c = crate::ical::parse_components(VTZ).unwrap().remove(0);
        assert!(tz.register_vtimezone(&c));
        assert!(tz.is_known("Custom Paris"));
        let z = tz.zone("Custom Paris").unwrap();
        assert_eq!(z.offset_at(utc(2026, 3, 29, 0, 59).0), 3600);
        assert_eq!(z.offset_at(utc(2026, 3, 29, 1, 0).0), 7200);
        assert_eq!(z.offset_at(utc(2026, 10, 25, 0, 59).0), 7200);
        assert_eq!(z.offset_at(utc(2026, 10, 25, 1, 0).0), 3600);
        assert_eq!(z.offset_at(utc(2500, 7, 1, 0, 0).0), 7200); // beyond the horizon
        assert_eq!(z.offset_at(utc(1960, 7, 1, 0, 0).0), 3600); // before the first onset
        assert_eq!(z.wall_to_utc(utc(2026, 7, 1, 9, 0)), utc(2026, 7, 1, 7, 0));
    }

    #[test]
    fn generated_vtimezone_matches_embedded_rule() {
        let tz = Tz::fixed(0);
        for name in [
            "Europe/Paris",
            "America/New_York",
            "Australia/Sydney",
            "Asia/Tokyo",
            "Asia/Kolkata",
            "America/Sao_Paulo",
            "Europe/London",
        ] {
            let c = tz.vtimezone_for(name).unwrap();
            let reg = Tz::fixed(0);
            // register under a different name to compare against the embedded rule
            let mut c2 = c.clone();
            c2.props[0].value = "Generated".into();
            assert!(reg.register_vtimezone(&c2));
            let (a, b) = (reg.zone("Generated").unwrap(), tz.zone(name).unwrap());
            for i in 0..400 {
                let t = utc(2025, 1, 1, 0, 0).0 + i * 86_400 / 2 * 3 + 1234;
                assert_eq!(a.offset_at(t), b.offset_at(t), "{name} {t}");
            }
        }
        let c = tz.vtimezone_for("Europe/Paris").unwrap();
        let mut s = String::new();
        crate::ical::write_component(&c, &mut s);
        assert!(s.contains("RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU"), "{s}");
        assert!(s.contains("TZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200"), "{s}");
        let tokyo = tz.vtimezone_for("Asia/Tokyo").unwrap();
        assert_eq!(tokyo.children.len(), 1);
        assert!(tz.vtimezone_for("Nowhere/Land").is_none());
    }

    #[test]
    fn when_for_local_choices() {
        let local = utc(2026, 7, 1, 9, 0);
        let p = paris();
        assert_eq!(
            p.when_for_local(local, None, false),
            When::Zoned(local, "Europe/Paris".into())
        );
        // editing keeps the original zone: Paris 09:00 local is 03:00 in New York
        assert_eq!(
            p.when_for_local(local, Some("America/New_York"), true),
            When::Zoned(utc(2026, 7, 1, 3, 0), "America/New_York".into())
        );
        // unresolvable zone keeps the wall time
        assert_eq!(
            p.when_for_local(local, Some("Nowhere"), true),
            When::Zoned(local, "Nowhere".into())
        );
        let f = Tz::fixed(7200);
        assert_eq!(
            f.when_for_local(local, None, false),
            When::Utc(utc(2026, 7, 1, 7, 0))
        );
        assert_eq!(f.when_for_local(local, None, true), When::Floating(local));
    }
}
