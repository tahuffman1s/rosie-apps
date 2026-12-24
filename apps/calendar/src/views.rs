//! Month, week and day view models. Pure data: the UI only draws these.

use crate::civil::{Date, Ndt, Weekday};
use crate::event::Event;
use crate::expand::{expand_all, Occurrence};
use crate::tz::Tz;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewConfig {
    /// First column of month/week grids (Monday by default).
    pub week_start: Weekday,
}

impl Default for ViewConfig {
    fn default() -> Self {
        ViewConfig {
            week_start: Weekday::Mon,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayCell {
    pub date: Date,
    /// Belongs to the displayed month (always true in week views).
    pub in_month: bool,
    pub is_today: bool,
    /// Every occurrence touching this day: all-day first, then by start time.
    pub events: Vec<Occurrence>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthView {
    pub year: i32,
    pub month: u8,
    /// Column headers in display order.
    pub headers: [Weekday; 7],
    /// 4 to 6 rows of 7 days.
    pub weeks: Vec<[DayCell; 7]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeekView {
    pub headers: [Weekday; 7],
    pub days: [DayCell; 7],
}

/// A timed event within a day, clipped to that day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimedEntry {
    pub occ: Occurrence,
    /// Seconds from the day's midnight; 0..=86400.
    pub from_secs: i64,
    pub to_secs: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayView {
    pub date: Date,
    pub is_today: bool,
    pub all_day: Vec<Occurrence>,
    pub timed: Vec<TimedEntry>,
}

fn headers(cfg: &ViewConfig) -> [Weekday; 7] {
    let mut h = [Weekday::Mon; 7];
    for (i, x) in h.iter_mut().enumerate() {
        *x = Weekday::from_index(cfg.week_start.index() + i as i64);
    }
    h
}

fn sort_cell(v: &mut [Occurrence]) {
    v.sort_by(|a, b| (!a.all_day, a.start, &a.uid).cmp(&(!b.all_day, b.start, &b.uid)));
}

fn cells(
    events: &[Event],
    first: Date,
    n: i64,
    today: Date,
    tz: &Tz,
    in_month: impl Fn(Date) -> bool,
) -> Vec<DayCell> {
    let occ = expand_all(events, first.midnight(), first.add_days(n).midnight(), tz);
    (0..n)
        .map(|i| {
            let date = first.add_days(i);
            let mut ev: Vec<Occurrence> = occ.iter().filter(|o| o.covers(date)).cloned().collect();
            sort_cell(&mut ev);
            DayCell {
                date,
                in_month: in_month(date),
                is_today: date == today,
                events: ev,
            }
        })
        .collect()
}

/// Start of the grid row containing `d`.
pub fn week_start_of(d: Date, cfg: &ViewConfig) -> Date {
    d.add_days(-(d.weekday().index() - cfg.week_start.index()).rem_euclid(7))
}

pub fn month_view(
    events: &[Event],
    year: i32,
    month: u8,
    today: Date,
    cfg: &ViewConfig,
    tz: &Tz,
) -> MonthView {
    let first = Date::ymd(year, month, 1);
    let grid_start = week_start_of(first, cfg);
    let lead = first.days() - grid_start.days();
    let rows = (lead + first.days_in_month() as i64 + 6) / 7;
    let flat = cells(events, grid_start, rows * 7, today, tz, |d| {
        d.year == year && d.month == month
    });
    let mut it = flat.into_iter();
    let weeks = (0..rows)
        .map(|_| std::array::from_fn(|_| it.next().unwrap()))
        .collect();
    MonthView {
        year,
        month,
        headers: headers(cfg),
        weeks,
    }
}

pub fn week_view(events: &[Event], date: Date, today: Date, cfg: &ViewConfig, tz: &Tz) -> WeekView {
    let first = week_start_of(date, cfg);
    let mut it = cells(events, first, 7, today, tz, |_| true).into_iter();
    WeekView {
        headers: headers(cfg),
        days: std::array::from_fn(|_| it.next().unwrap()),
    }
}

pub fn day_view(events: &[Event], date: Date, today: Date, _cfg: &ViewConfig, tz: &Tz) -> DayView {
    let cell = cells(events, date, 1, today, tz, |_| true).pop().unwrap();
    let mut all_day = Vec::new();
    let mut timed = Vec::new();
    let (ds, de) = (date.midnight(), date.add_days(1).midnight());
    for o in cell.events {
        if o.all_day {
            all_day.push(o);
        } else {
            let from = (o.start.max(ds).0 - ds.0).clamp(0, 86400);
            let to = (o.end.min(de).0 - ds.0).clamp(from, 86400);
            timed.push(TimedEntry {
                occ: o,
                from_secs: from,
                to_secs: to,
            });
        }
    }
    timed.sort_by_key(|t| (t.from_secs, t.to_secs));
    DayView {
        date,
        is_today: date == today,
        all_day,
        timed,
    }
}

/// Previous/next month helper for navigation.
pub fn shift_month(year: i32, month: u8, delta: i64) -> (i32, u8) {
    crate::civil::ym_add(year, month, delta)
}

/// Convert unix seconds to the device-local `Ndt`.
pub fn local_now(unix_secs: i64, tz: &Tz) -> Ndt {
    tz.utc_to_local(Ndt(unix_secs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::When;

    fn ev(uid: &str, s: When, e: Option<When>) -> Event {
        let mut x = Event::new(uid, s, e);
        x.uid = uid.into();
        x
    }
    fn dt(y: i32, m: u8, d: u8, h: u32) -> When {
        When::Floating(Ndt::from_parts(Date::ymd(y, m, d), h, 0, 0))
    }

    #[test]
    fn month_grid_dec_2026_monday_first() {
        // Dec 1 2026 is a Tuesday: 1 leading day (Nov 30), 31 days -> 32 cells -> 5 rows.
        let today = Date::ymd(2026, 12, 9);
        let m = month_view(&[], 2026, 12, today, &ViewConfig::default(), &Tz::fixed(0));
        assert_eq!(m.weeks.len(), 5);
        assert_eq!(m.weeks[0][0].date, Date::ymd(2026, 11, 30));
        assert!(!m.weeks[0][0].in_month && m.weeks[0][1].in_month);
        assert_eq!(m.weeks[4][6].date, Date::ymd(2027, 1, 3));
        assert!(m.weeks.iter().flatten().filter(|c| c.is_today).count() == 1);
        assert_eq!(m.headers[0], Weekday::Mon);
    }

    #[test]
    fn month_grid_sunday_first_and_row_counts() {
        let sun = ViewConfig {
            week_start: Weekday::Sun,
        };
        // Feb 2026 starts on Sunday and has 28 days: exactly 4 rows with Sunday-first.
        let m = month_view(&[], 2026, 2, Date::ymd(2026, 2, 1), &sun, &Tz::fixed(0));
        assert_eq!(m.weeks.len(), 4);
        assert_eq!(m.weeks[0][0].date, Date::ymd(2026, 2, 1));
        // Monday-first: Feb 1 is the 7th column -> 5 rows.
        let m = month_view(
            &[],
            2026,
            2,
            Date::ymd(2026, 2, 1),
            &ViewConfig::default(),
            &Tz::fixed(0),
        );
        assert_eq!(m.weeks.len(), 5);
        // 6 rows: Aug 2026 starts Saturday, 31 days, Monday-first -> 5+31=36 -> 6 rows.
        let m = month_view(
            &[],
            2026,
            8,
            Date::ymd(2026, 8, 1),
            &ViewConfig::default(),
            &Tz::fixed(0),
        );
        assert_eq!(m.weeks.len(), 6);
        assert_eq!(m.headers[0], Weekday::Mon);
        assert_eq!(headers(&sun)[0], Weekday::Sun);
    }

    #[test]
    fn year_boundary_months() {
        let m = month_view(
            &[],
            2027,
            1,
            Date::ymd(2027, 1, 1),
            &ViewConfig::default(),
            &Tz::fixed(0),
        );
        assert_eq!(m.weeks[0][0].date, Date::ymd(2026, 12, 28));
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2027, 1, -1), (2026, 12));
    }

    #[test]
    fn events_land_in_cells_multi_day_spans() {
        let e = ev(
            "trip",
            When::Date(Date::ymd(2026, 12, 9)),
            Some(When::Date(Date::ymd(2026, 12, 12))),
        );
        let t = ev("t", dt(2026, 12, 10, 9), Some(dt(2026, 12, 10, 10)));
        let m = month_view(
            &[e, t],
            2026,
            12,
            Date::ymd(2026, 12, 9),
            &ViewConfig::default(),
            &Tz::fixed(0),
        );
        let cell = |d: u8| {
            m.weeks
                .iter()
                .flatten()
                .find(|c| c.date == Date::ymd(2026, 12, d))
                .unwrap()
        };
        assert_eq!(cell(8).events.len(), 0);
        assert_eq!(cell(9).events.len(), 1);
        assert_eq!(cell(11).events.len(), 1);
        assert_eq!(cell(12).events.len(), 0);
        let c10 = cell(10);
        assert_eq!(c10.events.len(), 2);
        assert!(c10.events[0].all_day); // all-day sorts first
    }

    #[test]
    fn week_view_headers() {
        let w = week_view(
            &[],
            Date::ymd(2026, 12, 9),
            Date::ymd(2026, 12, 9),
            &ViewConfig::default(),
            &Tz::fixed(0),
        );
        assert_eq!(w.days[0].date, Date::ymd(2026, 12, 7));
        assert_eq!(w.days[6].date, Date::ymd(2026, 12, 13));
        assert!(w.days[2].is_today);
    }

    #[test]
    fn day_view_timed_and_all_day_and_clipping() {
        let all = ev("h", When::Date(Date::ymd(2026, 12, 9)), None);
        let a = ev("a", dt(2026, 12, 9, 14), Some(dt(2026, 12, 9, 15)));
        let b = ev("b", dt(2026, 12, 9, 8), Some(dt(2026, 12, 9, 9)));
        let night = ev("n", dt(2026, 12, 8, 22), Some(dt(2026, 12, 9, 2)));
        let d = day_view(
            &[all, a, b, night],
            Date::ymd(2026, 12, 9),
            Date::ymd(2026, 12, 9),
            &ViewConfig::default(),
            &Tz::fixed(0),
        );
        assert_eq!(d.all_day.len(), 1);
        let uids: Vec<&str> = d.timed.iter().map(|t| t.occ.uid.as_str()).collect();
        assert_eq!(uids, vec!["n", "b", "a"]);
        assert_eq!((d.timed[0].from_secs, d.timed[0].to_secs), (0, 7200));
        assert_eq!(
            (d.timed[2].from_secs, d.timed[2].to_secs),
            (14 * 3600, 15 * 3600)
        );
        assert!(d.is_today);
    }
}
