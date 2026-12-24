//! What the almanac says about one day at one place, in words.

use rosie_app::rosie_platform::LocalTime;

use crate::sky::{self, Sun};

pub const DAY: i64 = 86_400;
pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// Days since 1970-01-01 of a date (Howard Hinnant's days_from_civil).
pub fn day_number(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Unix seconds of a time in UTC.
pub fn unix(y: i64, m: i64, d: i64, hour: i64, minute: i64) -> i64 {
    day_number(y, m, d) * DAY + hour * 3600 + minute * 60
}

fn date(day: i64) -> LocalTime {
    LocalTime::from_unix(day * DAY, 0)
}

/// "Monday 21 December".
pub fn long_date(day: i64) -> String {
    format!(
        "{} {}",
        WEEKDAYS[date(day).weekday as usize % 7],
        short_date(day)
    )
}

/// "21 December".
pub fn short_date(day: i64) -> String {
    let t = date(day);
    format!("{} {}", t.day, MONTHS[(t.month as usize).clamp(1, 12) - 1])
}

/// The first day of the month `day` is in, `by` months on, and how many days that month has.
pub fn month_of(day: i64, by: i64) -> (i64, i64) {
    let t = date(day);
    let months = i64::from(t.year) * 12 + i64::from(t.month) - 1 + by;
    let first = |n: i64| day_number(n.div_euclid(12), n.rem_euclid(12) + 1, 1);
    (first(months), first(months + 1) - first(months))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    New,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
    Full,
    WaningGibbous,
    LastQuarter,
    WaningCrescent,
}

impl Phase {
    pub fn text(self) -> &'static str {
        match self {
            Phase::New => "New moon",
            Phase::WaxingCrescent => "Waxing crescent",
            Phase::FirstQuarter => "First quarter",
            Phase::WaxingGibbous => "Waxing gibbous",
            Phase::Full => "Full moon",
            Phase::WaningGibbous => "Waning gibbous",
            Phase::LastQuarter => "Last quarter",
            Phase::WaningCrescent => "Waning crescent",
        }
    }
}

/// The phase on the day from `from` to `to`: new, full and the quarters on the day they fall,
/// what is between them on the others.
pub fn phase(from: i64, to: i64) -> Phase {
    const EXACT: [Phase; 4] = [
        Phase::New,
        Phase::FirstQuarter,
        Phase::Full,
        Phase::LastQuarter,
    ];
    const BETWEEN: [Phase; 4] = [
        Phase::WaxingCrescent,
        Phase::WaxingGibbous,
        Phase::WaningGibbous,
        Phase::WaningCrescent,
    ];
    let a = (sky::elongation(from as f64) / 90.0) as usize % 4;
    let b = (sky::elongation(to as f64) / 90.0) as usize % 4;
    if a == b {
        BETWEEN[a]
    } else {
        EXACT[b]
    }
}

/// A day of the almanac.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Days since 1970-01-01, local.
    pub day: i64,
    /// Its first second and the one after its last, UTC.
    pub from: i64,
    pub to: i64,
    pub phase: Phase,
    /// The moon in the evening (at 21:00): how far round it is (degrees), how much is lit.
    pub elongation: f64,
    pub lit: f64,
    /// The next new or full moon after this day, whichever comes first, and its day.
    pub next: (Phase, i64),
    /// The equinox or solstice on this day or next after it, and its day.
    pub season: (u8, i64),
}

impl Page {
    /// The day `day` on a clock `offset` seconds ahead of UTC.
    pub fn new(day: i64, offset: i32) -> Page {
        let from = day * DAY - i64::from(offset);
        let to = from + DAY;
        let evening = (from + 21 * 3600) as f64;
        let local = |t: i64| (t + i64::from(offset)).div_euclid(DAY);
        let (new, full) = (sky::next_phase(0, to), sky::next_phase(2, to));
        let season = (0..4)
            .map(|w| (w, sky::next_season(w, from)))
            .min_by_key(|(_, t)| *t)
            .unwrap_or((0, from));
        Page {
            day,
            from,
            to,
            phase: phase(from, to),
            elongation: sky::elongation(evening),
            lit: sky::lit(evening),
            next: if new < full {
                (Phase::New, local(new))
            } else {
                (Phase::Full, local(full))
            },
            season: (season.0, local(season.1)),
        }
    }

    pub fn light(&self, at: (f64, f64)) -> Light {
        let noon = self.from + DAY / 2;
        let sun = sky::sun_day(noon, at);
        let length = |days: i64| sky::sun_day(noon + days * DAY, at).daylight();
        Light {
            sun,
            since_yesterday: sun.daylight() - length(-1),
            in_a_week: length(7) - sun.daylight(),
            moon: sky::moon_day(self.from, self.to, at),
            moon_up: sky::moon_up(noon, at),
        }
    }

    /// "Full moon on 24 December", "New moon tomorrow".
    pub fn next_text(&self) -> String {
        format!("{} {}", self.next.0.text(), self.when(self.next.1))
    }

    /// "Winter solstice today", "Spring equinox in 12 days". `south`: seen from the southern
    /// half of the world.
    pub fn season_text(&self, south: bool) -> String {
        let name = [
            "Spring equinox",
            "Summer solstice",
            "Autumn equinox",
            "Winter solstice",
        ][(self.season.0 as usize + if south { 2 } else { 0 }) % 4];
        match self.season.1 - self.day {
            n if n > 1 => format!("{name} in {n} days"),
            _ => format!("{name} {}", self.when(self.season.1)),
        }
    }

    fn when(&self, day: i64) -> String {
        match day - self.day {
            0 => "today".into(),
            1 => "the next day".into(),
            _ => format!("on {}", short_date(day)),
        }
    }
}

/// The sun and the moon over a place on a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Light {
    pub sun: Sun,
    /// Seconds of daylight more than the day before.
    pub since_yesterday: i64,
    /// Seconds more a week later.
    pub in_a_week: i64,
    pub moon: (Option<i64>, Option<i64>),
    /// Whether the moon is up at noon: all day, when it neither rises nor sets.
    pub moon_up: bool,
}

impl Light {
    /// "7 h 50 min".
    pub fn length_text(&self) -> String {
        let m = (self.sun.daylight() + 30) / 60;
        format!("{} h {} min", m / 60, m % 60)
    }

    /// "Rises 13:09 · Sets 5:07", with `clock` to write a time.
    pub fn moon_text(&self, clock: impl Fn(i64) -> String) -> String {
        match self.moon {
            (Some(r), Some(s)) => format!("Rises {} \u{b7} Sets {}", clock(r), clock(s)),
            (Some(r), None) => format!("Rises {}, does not set", clock(r)),
            (None, Some(s)) => format!("Sets {}, does not rise", clock(s)),
            (None, None) if self.moon_up => "Above the horizon all day".into(),
            (None, None) => "Below the horizon all day".into(),
        }
    }

    /// "2 min 5 s longer than the day before".
    pub fn change_text(&self) -> String {
        let s = self.since_yesterday.abs();
        if s == 0 && !matches!(self.sun, Sun::Rises(..)) {
            return "As the day before".into();
        }
        // Rising and setting are not known to the second.
        if s < 5 {
            return "As long as the day before".into();
        }
        let long = if s >= 60 {
            format!("{} min {} s", s / 60, s % 60)
        } else {
            format!("{s} s")
        };
        format!(
            "{long} {} than the day before",
            if self.since_yesterday > 0 {
                "longer"
            } else {
                "shorter"
            }
        )
    }

    /// A line about where the light is going.
    pub fn outlook(&self) -> String {
        let minutes = (self.in_a_week.abs() + 30) / 60;
        let min = |n: i64| {
            if n == 1 {
                "1 minute".to_string()
            } else {
                format!("{n} minutes")
            }
        };
        match self.sun {
            Sun::Up if self.in_a_week == 0 => "The sun does not set.".into(),
            Sun::Up => "The sun does not set, but nights are coming.".into(),
            Sun::Down if self.in_a_week == 0 => "The sun stays below the horizon.".into(),
            Sun::Down => "The sun is about to come back.".into(),
            Sun::Rises(..) if minutes == 0 => "The days hold still.".into(),
            Sun::Rises(..) if self.in_a_week > 0 && self.sun.daylight() < DAY / 2 => {
                format!("The light is coming back: {} more in a week.", min(minutes))
            }
            Sun::Rises(..) if self.in_a_week > 0 => {
                format!("The days are growing: {} more in a week.", min(minutes))
            }
            Sun::Rises(..) => format!(
                "The evenings are drawing in: {} less light in a week.",
                min(minutes)
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONDON: (f64, f64) = (51.51, -0.13);

    #[test]
    fn dates() {
        assert_eq!(day_number(1970, 1, 1), 0);
        assert_eq!(day_number(2000, 3, 1), 11_017);
        for day in (-1000..40_000).step_by(17) {
            let t = date(day);
            assert_eq!(day_number(t.year.into(), t.month.into(), t.day.into()), day);
        }
        assert_eq!(long_date(day_number(2026, 12, 21)), "Monday 21 December");
        let dec = day_number(2026, 12, 21);
        assert_eq!(month_of(dec, 0), (day_number(2026, 12, 1), 31));
        assert_eq!(month_of(dec, 2), (day_number(2027, 2, 1), 28));
        assert_eq!(month_of(dec, -12), (day_number(2025, 12, 1), 31));
    }

    #[test]
    fn the_shortest_day() {
        let p = Page::new(day_number(2026, 12, 21), 0);
        assert_eq!(p.phase, Phase::WaxingGibbous);
        assert_eq!(p.next_text(), "Full moon on 24 December");
        assert_eq!(p.season_text(false), "Winter solstice today");
        assert_eq!(p.season_text(true), "Summer solstice today");
        let l = p.light(LONDON);
        assert_eq!(l.length_text(), "7 h 50 min");
        assert!(
            l.outlook().starts_with("The light is coming back"),
            "{}",
            l.outlook()
        );
        // The day after, the solstice is over and the next is spring's.
        assert_eq!(
            Page::new(p.day + 1, 0).season_text(false),
            "Spring equinox in 88 days"
        );
    }

    #[test]
    fn a_phase_falls_on_one_day_by_the_local_clock() {
        // Full on 2026-12-24 at 01:28 UTC: still the 23rd in New York.
        let full = day_number(2026, 12, 24);
        assert_eq!(Page::new(full, 0).phase, Phase::Full);
        assert_eq!(Page::new(full, -5 * 3600).phase, Phase::WaningGibbous);
        assert_eq!(Page::new(full - 1, -5 * 3600).phase, Phase::Full);
        assert_eq!(Page::new(full - 1, 0).next_text(), "Full moon the next day");
        // A year has 12 or 13 of each, one day each.
        let year: Vec<Phase> = (0..365)
            .map(|d| Page::new(day_number(2026, 1, 1) + d, 0).phase)
            .collect();
        for p in [
            Phase::New,
            Phase::FirstQuarter,
            Phase::Full,
            Phase::LastQuarter,
        ] {
            assert!(
                (12..=13).contains(&year.iter().filter(|x| **x == p).count()),
                "{p:?}"
            );
        }
    }

    #[test]
    fn words_for_the_light() {
        let light = |sun, since_yesterday, in_a_week| Light {
            sun,
            since_yesterday,
            in_a_week,
            moon: (None, None),
            moon_up: true,
        };
        let (short, long) = (
            Sun::Rises(0, 8 * 3600),
            Sun::Rises(0, 14 * 3600 + 59 * 60 + 40),
        );
        assert_eq!(light(long, 125, 900).length_text(), "15 h 0 min");
        assert_eq!(
            light(long, 125, 900).change_text(),
            "2 min 5 s longer than the day before"
        );
        assert_eq!(
            light(long, -42, 900).change_text(),
            "42 s shorter than the day before"
        );
        assert_eq!(
            light(long, 2, 900).change_text(),
            "As long as the day before"
        );
        assert_eq!(
            light(short, 1, 900).outlook(),
            "The light is coming back: 15 minutes more in a week."
        );
        assert_eq!(
            light(long, 1, 60).outlook(),
            "The days are growing: 1 minute more in a week."
        );
        assert_eq!(
            light(long, 1, -900).outlook(),
            "The evenings are drawing in: 15 minutes less light in a week."
        );
        assert_eq!(light(short, 1, 20).outlook(), "The days hold still.");
        assert_eq!(
            light(Sun::Down, 0, 3600).outlook(),
            "The sun is about to come back."
        );
        assert_eq!(light(Sun::Up, 0, 0).length_text(), "24 h 0 min");
        assert_eq!(light(Sun::Up, 0, 0).change_text(), "As the day before");
    }

    #[test]
    fn words_for_the_moon() {
        let text = |rise, set, moon_up| {
            Light {
                sun: Sun::Up,
                since_yesterday: 0,
                in_a_week: 0,
                moon: (rise, set),
                moon_up,
            }
            .moon_text(|t| t.to_string())
        };
        assert_eq!(text(Some(1), Some(2), true), "Rises 1 \u{b7} Sets 2");
        assert_eq!(text(Some(1), None, true), "Rises 1, does not set");
        assert_eq!(text(None, Some(2), true), "Sets 2, does not rise");
        // Tromsø, winter: a moon near full does not set, one near new does not rise.
        let tromso = (69.65, 18.96);
        let moon = |d| {
            Page::new(day_number(2026, 12, d), 3600)
                .light(tromso)
                .moon_text(|t| t.to_string())
        };
        assert_eq!(moon(22), "Above the horizon all day");
        assert_eq!(moon(9), "Below the horizon all day");
    }
}
