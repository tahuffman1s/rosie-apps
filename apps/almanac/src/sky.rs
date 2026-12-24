//! Where the sun and the moon are, after Jean Meeus, "Astronomical Algorithms" (2nd ed.):
//! the sun from chapter 25 (to about 0.01°), the moon from the largest terms of chapter 47 (to
//! about 0.02°). Times are Unix seconds (UTC). Good for the years around now: rising and
//! setting to a minute or two, the phases of the moon to a few minutes.

/// Seconds that the even time of the formulas is ahead of UTC, about now.
const DELTA_T: f64 = 70.0;
const DAY: i64 = 86_400;
/// Mean time from one new moon to the next, in seconds.
const SYNODIC: f64 = 29.530_588_9 * 86_400.0;
const YEAR: f64 = 365.2422 * 86_400.0;

/// Days since 2000-01-01 12:00.
fn days(t: f64) -> f64 {
    (t - 946_728_000.0) / 86_400.0
}

/// Julian centuries of even time since 2000.
fn centuries(t: f64) -> f64 {
    days(t + DELTA_T) / 36_525.0
}

fn turn(deg: f64) -> f64 {
    deg.rem_euclid(360.0)
}

/// `deg` as −180 to 180.
fn half_turn(deg: f64) -> f64 {
    turn(deg + 180.0) - 180.0
}

/// The sun's apparent longitude along the ecliptic, in degrees.
pub fn sun_longitude(t: f64) -> f64 {
    let c = centuries(t);
    let mean = 280.46646 + 36_000.76983 * c + 0.0003032 * c * c;
    let m = (357.52911 + 35_999.05029 * c - 0.0001537 * c * c).to_radians();
    let centre = (1.914602 - 0.004817 * c) * m.sin()
        + (0.019993 - 0.000101 * c) * (2.0 * m).sin()
        + 0.000289 * (3.0 * m).sin();
    turn(mean + centre - 0.00569 + nutation(c))
}

/// The largest term of the nutation in longitude, in degrees.
fn nutation(c: f64) -> f64 {
    -0.00478 * (125.04 - 1934.136 * c).to_radians().sin()
}

/// The moon's place: apparent longitude and latitude on the ecliptic (degrees), distance (km).
#[derive(Clone, Copy, Debug)]
pub struct Moon {
    pub lon: f64,
    pub lat: f64,
    pub km: f64,
}

/// Terms of table 47.A: multiples of D, M, M', F and the size in 10^-6 degree.
const LON: [([i8; 4], f64); 26] = [
    ([0, 0, 1, 0], 6_288_774.0),
    ([2, 0, -1, 0], 1_274_027.0),
    ([2, 0, 0, 0], 658_314.0),
    ([0, 0, 2, 0], 213_618.0),
    ([0, 1, 0, 0], -185_116.0),
    ([0, 0, 0, 2], -114_332.0),
    ([2, 0, -2, 0], 58_793.0),
    ([2, -1, -1, 0], 57_066.0),
    ([2, 0, 1, 0], 53_322.0),
    ([2, -1, 0, 0], 45_758.0),
    ([0, 1, -1, 0], -40_923.0),
    ([1, 0, 0, 0], -34_720.0),
    ([0, 1, 1, 0], -30_383.0),
    ([2, 0, 0, -2], 15_327.0),
    ([0, 0, 1, 2], -12_528.0),
    ([0, 0, 1, -2], 10_980.0),
    ([4, 0, -1, 0], 10_675.0),
    ([0, 0, 3, 0], 10_034.0),
    ([4, 0, -2, 0], 8_548.0),
    ([2, 1, -1, 0], -7_888.0),
    ([2, 1, 0, 0], -6_766.0),
    ([1, 0, -1, 0], -5_163.0),
    ([1, 1, 0, 0], 4_987.0),
    ([2, -1, 1, 0], 4_036.0),
    ([2, 0, 2, 0], 3_994.0),
    ([4, 0, 0, 0], 3_861.0),
];
/// Terms of table 47.B, the same way.
const LAT: [([i8; 4], f64); 13] = [
    ([0, 0, 0, 1], 5_128_122.0),
    ([0, 0, 1, 1], 280_602.0),
    ([0, 0, 1, -1], 277_693.0),
    ([2, 0, 0, -1], 173_237.0),
    ([2, 0, -1, 1], 55_413.0),
    ([2, 0, -1, -1], 46_271.0),
    ([2, 0, 0, 1], 32_573.0),
    ([0, 0, 2, 1], 17_198.0),
    ([2, 0, 1, -1], 9_266.0),
    ([0, 0, 2, -1], 8_822.0),
    ([2, -1, 0, -1], 8_216.0),
    ([2, 0, -2, -1], 4_324.0),
    ([2, 0, 1, 1], 4_200.0),
];
/// The distance's terms, in metres.
const DIST: [([i8; 4], f64); 5] = [
    ([0, 0, 1, 0], -20_905_355.0),
    ([2, 0, -1, 0], -3_699_111.0),
    ([2, 0, 0, 0], -2_955_968.0),
    ([0, 0, 2, 0], -569_925.0),
    ([0, 1, 0, 0], 48_888.0),
];

pub fn moon(t: f64) -> Moon {
    let c = centuries(t);
    let mean = 218.3164477 + 481_267.88123421 * c - 0.0015786 * c * c;
    let args = [
        297.8501921 + 445_267.1114034 * c - 0.0018819 * c * c,
        357.5291092 + 35_999.0502909 * c - 0.0001536 * c * c,
        134.9633964 + 477_198.8675055 * c + 0.0087414 * c * c,
        93.2720950 + 483_202.0175233 * c - 0.0036539 * c * c,
    ];
    let angle = |k: &[i8; 4]| {
        k.iter()
            .zip(args)
            .map(|(k, a)| f64::from(*k) * a)
            .sum::<f64>()
            .to_radians()
    };
    let sines =
        |terms: &[([i8; 4], f64)]| terms.iter().map(|(k, a)| a * angle(k).sin()).sum::<f64>() / 1e6;
    Moon {
        lon: turn(mean + sines(&LON) + nutation(c)),
        lat: sines(&LAT),
        km: 385_000.56 + DIST.iter().map(|(k, a)| a * angle(k).cos()).sum::<f64>() / 1000.0,
    }
}

/// How far the moon is ahead of the sun: 0 new, 90 first quarter, 180 full, 270 last quarter.
pub fn elongation(t: f64) -> f64 {
    turn(moon(t).lon - sun_longitude(t))
}

/// The part of the moon's disc that is lit, 0 to 1.
pub fn lit(t: f64) -> f64 {
    let m = moon(t);
    (1.0 - m.lat.to_radians().cos() * (m.lon - sun_longitude(t)).to_radians().cos()) / 2.0
}

/// The first time after `t` that `angle` (which goes round once in `period`) is `target`.
fn next_at(angle: impl Fn(f64) -> f64, target: f64, period: f64, t: f64) -> f64 {
    let mut x = t + turn(target - angle(t)) / 360.0 * period;
    for _ in 0..12 {
        x += half_turn(target - angle(x)) / 360.0 * period;
    }
    // The steps may end just before `t` when it is at the target already.
    if x <= t {
        return next_at(angle, target, period, t + period / 8.0);
    }
    x
}

/// The next time after `t` that the moon is `quarter` quarters ahead of the sun (0 new, 2 full).
pub fn next_phase(quarter: u8, t: i64) -> i64 {
    next_at(elongation, f64::from(quarter) * 90.0, SYNODIC, t as f64).round() as i64
}

/// The next equinox or solstice after `t`: 0 March, 1 June, 2 September, 3 December.
pub fn next_season(which: u8, t: i64) -> i64 {
    next_at(sun_longitude, f64::from(which) * 90.0, YEAR, t as f64).round() as i64
}

/// The height above the horizon, in degrees, of what stands at (`lon`, `lat`) on the ecliptic.
fn altitude(t: f64, lon: f64, lat: f64, at: (f64, f64)) -> f64 {
    let c = centuries(t);
    let tilt = (23.439291 - 0.0130042 * c + 0.00256 * (125.04 - 1934.136 * c).to_radians().cos())
        .to_radians();
    let (l, b) = (lon.to_radians(), lat.to_radians());
    let ra = (l.sin() * tilt.cos() - b.tan() * tilt.sin()).atan2(l.cos());
    let dec = (b.sin() * tilt.cos() + b.cos() * tilt.sin() * l.sin()).asin();
    let sidereal = 280.46061837 + 360.98564736629 * days(t) + nutation(c) * tilt.cos();
    let hour = (sidereal + at.1).to_radians() - ra;
    let phi = at.0.to_radians();
    (phi.sin() * dec.sin() + phi.cos() * dec.cos() * hour.cos())
        .asin()
        .to_degrees()
}

/// The height of the sun's centre over (latitude, longitude east), without refraction.
pub fn sun_altitude(t: f64, at: (f64, f64)) -> f64 {
    altitude(t, sun_longitude(t), 0.0, at)
}

/// The sun's upper edge is seen on the horizon when its centre is this high.
pub const SUN_EDGE: f64 = -0.833;

/// How far the moon's upper edge is above the horizon it is seen on: rising and setting is 0.
/// The moon is near enough that it matters that we stand on the surface.
fn moon_edge(t: f64, at: (f64, f64)) -> f64 {
    let m = moon(t);
    let parallax = (6378.14 / m.km).asin().to_degrees();
    altitude(t, m.lon, m.lat, at) - (0.7275 * parallax - 0.5667)
}

/// When `f` first goes through 0, upwards or downwards, from `from` to `to`.
fn crossing(f: impl Fn(f64) -> f64, up: bool, from: i64, to: i64) -> Option<i64> {
    const STEP: i64 = 600;
    let above = |t: i64| f(t as f64) >= 0.0;
    let mut a = from;
    let mut was = above(a);
    while a < to {
        let b = (a + STEP).min(to);
        let is = above(b);
        if is != was && is == up {
            let (mut lo, mut hi) = (a, b);
            while hi - lo > 1 {
                let mid = (lo + hi) / 2;
                if above(mid) == was {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            return Some(hi);
        }
        (a, was) = (b, is);
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sun {
    /// Rises and sets, at these times.
    Rises(i64, i64),
    /// Up all day (the polar summer).
    Up,
    /// Down all day.
    Down,
}

impl Sun {
    /// Seconds of daylight.
    pub fn daylight(self) -> i64 {
        match self {
            Sun::Rises(up, down) => down - up,
            Sun::Up => DAY,
            Sun::Down => 0,
        }
    }
}

/// The sun's day around the noon that is nearest to `noon` at the place.
pub fn sun_day(noon: i64, at: (f64, f64)) -> Sun {
    // The sun is highest when its hour angle is 0; found on the curve, which is flat enough
    // there that a coarse look followed by a fine one does.
    let highest = |mid: i64, half: i64, step: i64| {
        (-half..=half)
            .map(|i| mid + i * step)
            .max_by(|a, b| sun_altitude(*a as f64, at).total_cmp(&sun_altitude(*b as f64, at)))
            .unwrap_or(mid)
    };
    let top = highest(highest(noon, 72, 600), 20, 60);
    let edge = |t: f64| sun_altitude(t, at) - SUN_EDGE;
    if edge(top as f64) < 0.0 {
        return Sun::Down;
    }
    // Half a day and a little: near the polar day the sun sets almost at midnight.
    let half = DAY / 2 + 1200;
    let down = crossing(edge, false, top, top + half);
    // Backwards in time, rising is where the sun goes down.
    let up = crossing(|t| edge(-t), false, -top, -top + half).map(|t| -t);
    match (up, down) {
        (Some(u), Some(d)) => Sun::Rises(u, d),
        _ => Sun::Up,
    }
}

/// Whether the moon is over the horizon at `t`.
pub fn moon_up(t: i64, at: (f64, f64)) -> bool {
    moon_edge(t as f64, at) >= 0.0
}

/// When the moon rises and sets between `from` and `to`; on about one day a month it does not.
pub fn moon_day(from: i64, to: i64, at: (f64, f64)) -> (Option<i64>, Option<i64>) {
    let edge = |t: f64| moon_edge(t, at);
    (
        crossing(edge, true, from, to),
        crossing(edge, false, from, to),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day::unix;

    fn near(got: i64, want: i64, minutes: i64, what: &str) {
        assert!(
            (got - want).abs() <= minutes * 60,
            "{what}: {} minutes off",
            (got - want) as f64 / 60.0
        );
    }

    #[test]
    fn the_moon_of_the_worked_example() {
        // Meeus, example 47.a: 1992 April 12, 0h of even time.
        let m = moon(unix(1992, 4, 12, 0, 0) as f64 - DELTA_T);
        assert!((m.lon - 133.167).abs() < 0.03, "{m:?}");
        assert!((m.lat + 3.229).abs() < 0.03, "{m:?}");
        assert!((m.km - 368_409.7).abs() < 300.0, "{m:?}");
        assert!((lit(unix(1992, 4, 12, 0, 0) as f64) - 0.6786).abs() < 0.003);
    }

    #[test]
    fn the_sun_of_the_worked_example() {
        // Meeus, example 25.a: 1992 October 13, 0h of even time.
        let l = sun_longitude(unix(1992, 10, 13, 0, 0) as f64 - DELTA_T);
        assert!((l - 199.909).abs() < 0.01, "{l}");
    }

    #[test]
    fn phases_as_published() {
        for (q, want) in [
            (0, unix(2000, 1, 6, 18, 14)),
            (0, unix(2024, 4, 8, 18, 21)),
            (2, unix(2025, 3, 14, 6, 55)),
            (2, unix(2025, 9, 7, 18, 9)),
            (2, unix(2026, 3, 3, 11, 38)),
            (0, unix(2026, 8, 12, 17, 37)),
            (2, unix(2026, 12, 24, 1, 28)),
        ] {
            near(next_phase(q, want - 10 * DAY), want, 6, "phase");
            // From just after it, the next one is a month on.
            let after = next_phase(q, want + 3600) - want;
            assert!((29 * DAY..30 * DAY).contains(&after), "{after}");
        }
    }

    #[test]
    fn the_next_phase_is_always_ahead_and_within_a_month() {
        let mut t = unix(2026, 1, 1, 0, 0);
        for i in 0..400 {
            t += DAY + i * 37;
            for q in 0..4 {
                let n = next_phase(q, t);
                assert!(n >= t && n - t < 30 * DAY, "quarter {q} from {t}: {n}");
                assert!(half_turn(elongation(n as f64) - f64::from(q) * 90.0).abs() < 0.01);
            }
        }
    }

    #[test]
    fn seasons_as_published() {
        for (w, want) in [
            (0, unix(2024, 3, 20, 3, 6)),
            (1, unix(2025, 6, 21, 2, 42)),
            (2, unix(2025, 9, 22, 18, 19)),
            (0, unix(2026, 3, 20, 14, 46)),
            (3, unix(2026, 12, 21, 20, 50)),
        ] {
            near(next_season(w, want - 60 * DAY), want, 20, "season");
        }
    }

    #[test]
    fn sunrise_and_sunset_as_published() {
        // (place, noon there in UTC, rise, set)
        let cases = [
            (
                "London, June",
                (51.5, -0.13),
                unix(2026, 6, 21, 12, 0),
                unix(2026, 6, 21, 3, 43),
                unix(2026, 6, 21, 20, 21),
            ),
            (
                "New York, December",
                (40.71, -74.01),
                unix(2026, 12, 21, 17, 0),
                unix(2026, 12, 21, 12, 17),
                unix(2026, 12, 21, 21, 32),
            ),
            (
                "Sydney, December",
                (-33.87, 151.21),
                unix(2026, 12, 21, 2, 0),
                unix(2026, 12, 20, 18, 41),
                unix(2026, 12, 21, 9, 5),
            ),
        ];
        for (name, at, noon, rise, set) in cases {
            let Sun::Rises(r, s) = sun_day(noon, at) else {
                panic!("{name}")
            };
            near(r, rise, 3, name);
            near(s, set, 3, name);
        }
    }

    #[test]
    fn the_far_north_has_days_without_night_and_without_day() {
        let tromso = (69.65, 18.96);
        assert_eq!(sun_day(unix(2026, 6, 21, 11, 0), tromso), Sun::Up);
        assert_eq!(sun_day(unix(2026, 12, 21, 11, 0), tromso), Sun::Down);
        assert!(matches!(
            sun_day(unix(2026, 3, 20, 11, 0), tromso),
            Sun::Rises(..)
        ));
        // At the poles, where the sun is as high all day.
        assert_eq!(sun_day(unix(2026, 6, 21, 12, 0), (90.0, 0.0)), Sun::Up);
        assert_eq!(sun_day(unix(2026, 6, 21, 12, 0), (-90.0, 0.0)), Sun::Down);
    }

    #[test]
    fn in_a_total_eclipse_the_moon_stands_before_the_sun() {
        // Totality as published: Dallas on 2024-04-08 at 18:42, Reykjavik on 2026-08-12 at 17:48.
        for (name, at, t) in [
            ("Dallas", (32.78, -96.80), unix(2024, 4, 8, 18, 42)),
            ("Reykjavik", (64.15, -21.94), unix(2026, 8, 12, 17, 48)),
        ] {
            let t = t as f64;
            let m = moon(t);
            let centre = altitude(t, m.lon, m.lat, at);
            let seen = centre - (6378.14 / m.km * centre.to_radians().cos()).to_degrees();
            assert!(
                (seen - sun_altitude(t, at)).abs() < 0.1,
                "{name}: {seen} {}",
                sun_altitude(t, at)
            );
        }
    }

    #[test]
    fn a_full_moon_rises_about_sunset() {
        let london = (51.5, -0.13);
        let rise = moon_day(unix(2026, 3, 3, 0, 0), unix(2026, 3, 4, 0, 0), london)
            .0
            .unwrap();
        let Sun::Rises(_, set) = sun_day(unix(2026, 3, 3, 12, 0), london) else {
            panic!()
        };
        near(rise, set, 40, "full moon");
    }

    #[test]
    fn the_moon_rises_later_every_day_and_skips_one_a_month() {
        let from = unix(2026, 1, 1, 0, 0);
        let rises: Vec<Option<i64>> = (0..365)
            .map(|d| moon_day(from + d * DAY, from + (d + 1) * DAY, (40.71, -74.01)).0)
            .collect();
        assert!((12..=13).contains(&rises.iter().filter(|r| r.is_none()).count()));
        let times: Vec<i64> = rises.into_iter().flatten().collect();
        for w in times.windows(2) {
            assert!(
                (600..6000).contains(&(w[1] - w[0] - DAY)),
                "{}",
                w[1] - w[0]
            );
        }
    }
}
