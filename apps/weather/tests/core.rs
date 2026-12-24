//! Core tests: parsing real recorded responses, formatting, cache, settings, worker.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rosie_weather::api::*;
use rosie_weather::cache;
use rosie_weather::icons::Glyph;
use rosie_weather::model::*;
use rosie_weather::net::*;
use rosie_weather::settings::*;
use rosie_weather::time::*;
use rosie_weather::units::*;
use rosie_weather::wmo;

const FETCHED: i64 = 1_796_931_360;

fn fixture(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn place(name: &str, lat: f64, lon: f64) -> Place {
    Place {
        id: 1,
        name: name.into(),
        region: String::new(),
        country_code: String::new(),
        lat,
        lon,
        timezone: String::new(),
    }
}

fn forecast(name: &str) -> Forecast {
    parse_forecast(
        &fixture(&format!("forecast-{name}.json")),
        &place(name, 1.0, 2.0),
        FETCHED,
    )
    .unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn dt(y: i32, mo: u8, d: u8, h: u8, mi: u8) -> LocalDateTime {
    LocalDateTime {
        year: y,
        month: mo,
        day: d,
        hour: h,
        minute: mi,
    }
}

fn date(y: i32, m: u8, d: u8) -> LocalDate {
    LocalDate {
        year: y,
        month: m,
        day: d,
    }
}

// ---- forecast parsing ----

#[test]
fn forecast_fixtures_parse() {
    for (name, off, tz) in [
        ("phoenix", -25200, "America/Phoenix"),
        ("bergen", 3600, "Europe/Oslo"),
        ("helsinki", 7200, "Europe/Helsinki"),
        ("yellowknife", -21600, "America/Edmonton"),
        ("tokyo", 32400, "Asia/Tokyo"),
    ] {
        let f = forecast(name);
        assert_eq!(f.utc_offset_s, off, "{name}");
        assert_eq!(f.timezone, tz, "{name}");
        assert!(!f.tz_abbr.is_empty(), "{name}");
        assert_eq!(f.version, CACHE_VERSION);
        assert_eq!(f.fetched_unix, FETCHED);
        assert!(
            f.hourly.len() >= 24 && f.hourly.len() <= 48,
            "{name}: {}",
            f.hourly.len()
        );
        assert_eq!(f.daily.len(), 10, "{name}");
        assert!(
            f.daily[0].sunrise.is_some() && f.daily[0].sunset.is_some(),
            "{name}"
        );
        // Hourly starts at the current hour.
        let h0 = f.hourly[0].time;
        assert_eq!((h0.minute, h0 <= f.current.time), (0, true), "{name}");
        assert_eq!(h0.hour, f.current.time.hour, "{name}");
        // Daily starts on the place's today.
        assert_eq!(f.daily[0].date, date_of(f.current.time), "{name}");
        for d in &f.daily {
            assert!(d.tmin_c <= d.tmax_c);
        }
    }
}

#[test]
fn forecast_concrete_values() {
    let b = forecast("bergen");
    assert_eq!(b.current.time, dt(2026, 12, 10, 20, 30));
    assert!((b.current.temp_c - 2.3).abs() < 1e-4);
    assert_eq!(b.current.code, 61);
    assert_eq!(b.current.humidity, 97);
    assert_eq!(b.current.wind_dir_deg, 339);
    assert!(!b.current.is_day);
    assert_eq!(b.daily[0].date, date(2026, 12, 10));
    assert_eq!(b.daily[0].sunrise, Some(dt(2026, 12, 10, 9, 32)));
    let p = forecast("phoenix");
    assert!((p.current.temp_c - 21.1).abs() < 1e-4);
    assert_eq!(p.current.code, 0);
    assert_eq!(p.current.time, dt(2026, 12, 10, 12, 30));
    assert_eq!(p.daily[0].sunrise, Some(dt(2026, 12, 10, 7, 21)));
    let h = forecast("helsinki");
    assert!((h.current.temp_c + 0.5).abs() < 1e-4);
    assert_eq!(h.current.code, 73);
}

#[test]
fn tokyo_is_another_date_than_phoenix() {
    let (t, p) = (forecast("tokyo"), forecast("phoenix"));
    assert_eq!(date_of(t.current.time), date(2026, 12, 11));
    assert_eq!(date_of(p.current.time), date(2026, 12, 10));
    assert_eq!(t.daily[0].date, date(2026, 12, 11));
    // Both agree on the instant when placed with their own offsets.
    assert_eq!(place_now(FETCHED, t.utc_offset_s).hour, 4);
    assert_eq!(place_now(FETCHED, p.utc_offset_s).hour, 12);
    assert_eq!(place_now(FETCHED, t.utc_offset_s).day, 11);
    assert_eq!(place_now(FETCHED, p.utc_offset_s).day, 10);
}

#[test]
fn error_body_is_recognised() {
    let b = fixture("forecast-error-400.json");
    let reason = parse_api_error(&b).unwrap();
    assert!(reason.contains("Latitude"));
    let e = parse_forecast(&b, &place("x", 0.0, 0.0), 0).unwrap_err();
    assert_eq!(e, ApiError::Server(reason));
    assert!(e.message().contains("Latitude"));
    assert_eq!(parse_api_error(&fixture("forecast-bergen.json")), None);
    assert_eq!(parse_api_error(b"nope"), None);
}

#[test]
fn garbage_and_truncated_json_fail() {
    let p = place("x", 0.0, 0.0);
    let good = fixture("forecast-bergen.json");
    assert!(matches!(
        parse_forecast(&good[..good.len() / 2], &p, 0),
        Err(ApiError::Parse(_))
    ));
    assert!(matches!(
        parse_forecast(b"not json", &p, 0),
        Err(ApiError::Parse(_))
    ));
    assert!(matches!(
        parse_forecast(b"", &p, 0),
        Err(ApiError::Parse(_))
    ));
    assert!(matches!(
        parse_forecast(b"{}", &p, 0),
        Err(ApiError::Parse(_))
    ));
    assert!(parse_geocode(b"[1,2").is_err());
    let big = vec![b' '; MAX_BODY + 1];
    assert_eq!(parse_forecast(&big, &p, 0), Err(ApiError::TooLarge));
}

fn mutate(name: &str, f: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let mut v: serde_json::Value = serde_json::from_slice(&fixture(name)).unwrap();
    f(&mut v);
    serde_json::to_vec(&v).unwrap()
}

#[test]
fn mismatched_array_lengths_fail() {
    let p = place("x", 0.0, 0.0);
    let b = mutate("forecast-bergen.json", |v| {
        v["hourly"]["temperature_2m"].as_array_mut().unwrap().pop();
    });
    assert!(matches!(
        parse_forecast(&b, &p, 0),
        Err(ApiError::Malformed(_))
    ));
    let b = mutate("forecast-bergen.json", |v| {
        v["daily"]["sunset"].as_array_mut().unwrap().pop();
    });
    assert!(matches!(
        parse_forecast(&b, &p, 0),
        Err(ApiError::Malformed(_))
    ));
}

#[test]
fn nulls_are_handled() {
    let p = place("x", 0.0, 0.0);
    let b = mutate("forecast-bergen.json", |v| {
        v["hourly"]["temperature_2m"][3] = serde_json::Value::Null;
        v["hourly"]["precipitation_probability"][0] = serde_json::Value::Null;
        v["daily"]["temperature_2m_max"][2] = serde_json::Value::Null;
        v["daily"]["sunrise"][0] = serde_json::Value::Null;
    });
    let f = parse_forecast(&b, &p, 0).unwrap();
    let base = forecast("bergen");
    assert_eq!(f.hourly.len(), base.hourly.len() - 1);
    assert_eq!(f.hourly[0].precip_prob, None);
    assert_eq!(f.daily.len(), 9);
    assert_eq!(f.daily[0].sunrise, None);
    let b = mutate("forecast-bergen.json", |v| {
        v["current"]["temperature_2m"] = serde_json::Value::Null
    });
    assert!(matches!(
        parse_forecast(&b, &p, 0),
        Err(ApiError::Malformed(_))
    ));
    let b = mutate("forecast-bergen.json", |v| {
        v["daily"]["temperature_2m_min"]
            .as_array_mut()
            .unwrap()
            .fill(serde_json::Value::Null);
    });
    assert!(matches!(
        parse_forecast(&b, &p, 0),
        Err(ApiError::Malformed(_))
    ));
}

#[test]
fn hourly_starts_at_current_hour_and_is_capped() {
    let p = place("x", 0.0, 0.0);
    // Move "now" three hours ahead: the first three hours drop off.
    let b = mutate("forecast-bergen.json", |v| {
        v["current"]["time"] = "2026-12-10T23:10".into()
    });
    let f = parse_forecast(&b, &p, 0).unwrap();
    assert_eq!(f.hourly[0].time, dt(2026, 12, 10, 23, 0));
    // Many hours: capped at 48.
    let b = mutate("forecast-bergen.json", |v| {
        let h = v["hourly"].as_object_mut().unwrap();
        for (k, arr) in h.iter_mut() {
            let a = arr.as_array_mut().unwrap();
            let first = a[0].clone();
            let _ = k;
            while a.len() < 100 {
                a.push(first.clone());
            }
        }
    });
    let f = parse_forecast(&b, &p, 0).unwrap();
    assert_eq!(f.hourly.len(), MAX_HOURLY);
}

// ---- geocoding ----

#[test]
fn geocode_fixtures() {
    let r = parse_geocode(&fixture("geo-bergen.json")).unwrap();
    assert_eq!(r[0].name, "Bergen");
    assert_eq!(r[0].region, "Vestland, Norway");
    assert_eq!(r[0].country_code, "NO");
    assert_eq!(r[0].timezone, "Europe/Oslo");
    assert_eq!(r[0].id, 3161732);
    assert!((r[0].lat - 60.39299).abs() < 1e-6);
    let r = parse_geocode(&fixture("geo-springfield.json")).unwrap();
    assert!(r.len() > 1);
    let mut regions: Vec<&str> = r.iter().map(|p| p.region.as_str()).collect();
    regions.sort();
    regions.dedup();
    assert!(regions.len() > 1, "{regions:?}");
    let r = parse_geocode(&fixture("geo-saopaulo.json")).unwrap();
    assert!(r[0].name.contains('ã'), "{}", r[0].name);
    assert_eq!(parse_geocode(&fixture("geo-none.json")).unwrap(), vec![]);
}

#[test]
fn geocode_region_skips_duplicates_and_empties() {
    let b = br#"{"results":[{"id":1,"name":"Singapore","latitude":1.3,"longitude":103.8,"country":"Singapore","admin1":"Singapore"},
        {"id":2,"name":"Nowhere","latitude":1.0,"longitude":2.0,"country":"Land","admin1":""},
        {"name":"Bad","latitude":100.0,"longitude":2.0}]}"#;
    let r = parse_geocode(b).unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].region, "Singapore");
    assert_eq!(r[1].region, "Land");
}

// ---- URLs ----

#[test]
fn forecast_url_has_every_parameter() {
    let u = forecast_url(&place("Bergen", 60.39299, 5.32415));
    assert!(
        u.starts_with("https://api.open-meteo.com/v1/forecast?latitude=60.3930&longitude=5.3242&")
    );
    for part in [
        "current=temperature_2m,apparent_temperature,relative_humidity_2m,is_day,precipitation,weather_code,wind_speed_10m,wind_direction_10m,wind_gusts_10m",
        "hourly=temperature_2m,precipitation_probability,precipitation,weather_code,is_day",
        "daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_sum,precipitation_probability_max,sunrise,sunset,wind_speed_10m_max",
        "timezone=auto",
        "forecast_days=10",
        "forecast_hours=48",
    ] {
        assert!(u.contains(part), "missing {part}");
    }
    assert!(forecast_url(&place("x", -33.8688, 151.2093))
        .contains("latitude=-33.8688&longitude=151.2093"));
}

#[test]
fn geocode_url_encodes() {
    let u = geocode_url("  São Paulo ");
    assert_eq!(u, "https://geocoding-api.open-meteo.com/v1/search?name=S%C3%A3o%20Paulo&count=10&language=en&format=json");
    let u = geocode_url("Saint-Étienne, FR");
    assert!(u.contains("name=Saint-%C3%89tienne%2C%20FR&"), "{u}");
    assert!(geocode_url("a&b=c#d").contains("name=a%26b%3Dc%23d&"));
}

// ---- WMO ----

#[test]
fn wmo_table() {
    let known = [
        0, 1, 2, 3, 45, 48, 51, 53, 55, 56, 57, 61, 63, 65, 66, 67, 71, 73, 75, 77, 80, 81, 82, 85,
        86, 95, 96, 99,
    ];
    let mut texts = std::collections::HashSet::new();
    for c in known {
        let d = wmo::describe(c);
        assert!(d.known && !d.text.is_empty(), "{c}");
        assert_ne!(wmo::glyph(c, true), Glyph::Unknown, "{c}");
        texts.insert(d.text);
    }
    assert_eq!(texts.len(), known.len(), "texts are distinct");
    assert_eq!(wmo::text(0), "Clear");
    assert_eq!(wmo::text(3), "Overcast");
    assert_eq!(wmo::text(99), "Thunderstorm with heavy hail");
    assert_eq!(wmo::text(42), "Unknown (42)");
    assert!(!wmo::describe(42).known);
    assert_eq!(wmo::glyph(42, true), Glyph::Unknown);
}

#[test]
fn wmo_glyphs() {
    assert_eq!(wmo::glyph(0, true), Glyph::ClearDay);
    assert_eq!(wmo::glyph(1, false), Glyph::ClearNight);
    assert_eq!(wmo::glyph(2, true), Glyph::PartlyCloudyDay);
    assert_eq!(wmo::glyph(2, false), Glyph::PartlyCloudyNight);
    assert_eq!(wmo::glyph(3, false), Glyph::Cloudy);
    assert_eq!(wmo::glyph(48, true), Glyph::Fog);
    assert_eq!(wmo::glyph(53, true), Glyph::Drizzle);
    for c in [56, 57, 66, 67] {
        assert_eq!(wmo::glyph(c, true), Glyph::FreezingRain);
    }
    for c in [61, 63, 80, 81] {
        assert_eq!(wmo::glyph(c, true), Glyph::Rain);
    }
    assert_eq!(wmo::glyph(65, true), Glyph::HeavyRain);
    assert_eq!(wmo::glyph(82, true), Glyph::HeavyRain);
    for c in [71, 73, 75, 77, 85, 86] {
        assert_eq!(wmo::glyph(c, false), Glyph::Snow);
    }
    for c in [95, 96, 99] {
        assert_eq!(wmo::glyph(c, true), Glyph::Thunder);
    }
}

// ---- units ----

#[test]
fn unit_conversions() {
    assert_eq!(fmt_temp(0.0, TempUnit::F), "32°");
    assert_eq!(fmt_temp(-40.0, TempUnit::F), fmt_temp(-40.0, TempUnit::C));
    assert_eq!(fmt_temp(21.4, TempUnit::C), "21°");
    assert_eq!(fmt_temp(-0.2, TempUnit::C), "0°");
    assert_eq!(fmt_temp(-0.6, TempUnit::C), "-1°");
    assert_eq!(fmt_temp_unit(21.0, TempUnit::C), "21 °C");
    assert_eq!(fmt_temp_unit(21.0, TempUnit::F), "70 °F");
    assert_eq!(fmt_wind(36.0, WindUnit::Kmh), "36 km/h");
    assert_eq!(fmt_wind(36.0, WindUnit::Ms), "10 m/s");
    assert_eq!(fmt_wind(36.0, WindUnit::Mph), "22 mph");
    assert_eq!(fmt_wind(36.0, WindUnit::Kn), "19 kn");
    assert_eq!(fmt_wind(25.2, WindUnit::Kmh), "25 km/h");
    assert_eq!(fmt_precip(25.4, PrecipUnit::In), "1.00 in");
    assert_eq!(fmt_precip(0.4, PrecipUnit::Mm), "0.4 mm");
    assert_eq!(fmt_precip(0.5, PrecipUnit::In), "0.02 in");
    assert_eq!(fmt_precip(0.04, PrecipUnit::Mm), "0 mm");
    assert_eq!(fmt_precip(0.0, PrecipUnit::In), "0 in");
}

#[test]
fn compass_points() {
    assert_eq!(compass(0), "N");
    assert_eq!(compass(339), "NNW");
    assert_eq!(compass(359), "N");
    assert_eq!(compass(360), "N");
    assert_eq!(compass(90), "E");
    assert_eq!(compass(180), "S");
    assert_eq!(compass(270), "W");
    assert_eq!(compass(225), "SW");
    assert_eq!(compass(23), "NNE");
}

#[test]
fn unit_enums_cycle_and_default() {
    assert_eq!(
        (
            TempUnit::default(),
            WindUnit::default(),
            PrecipUnit::default(),
            ClockPref::default()
        ),
        (
            TempUnit::C,
            WindUnit::Kmh,
            PrecipUnit::Mm,
            ClockPref::System
        )
    );
    let mut w = WindUnit::Kmh;
    for _ in 0..4 {
        w = w.next();
    }
    assert_eq!(w, WindUnit::Kmh);
    assert_eq!(TempUnit::C.next().next(), TempUnit::C);
    assert_eq!(PrecipUnit::Mm.next(), PrecipUnit::In);
    assert_eq!(ClockPref::System.next().next().next(), ClockPref::System);
    assert!(!WindUnit::Ms.label().is_empty() && !ClockPref::H24.label().is_empty());
    assert!(resolve_h24(ClockPref::System, true) && !resolve_h24(ClockPref::System, false));
    assert!(!resolve_h24(ClockPref::H12, true) && resolve_h24(ClockPref::H24, false));
}

// ---- time ----

#[test]
fn time_parsing() {
    assert_eq!(
        parse_datetime("2026-12-10T20:30"),
        Some(dt(2026, 12, 10, 20, 30))
    );
    assert_eq!(parse_date("2026-12-10"), Some(date(2026, 12, 10)));
    for bad in [
        "",
        "2026-12-10T25:00",
        "2026-13-10",
        "2026-02-30",
        "2026-12-10 20:30",
        "2026-12-10T20:3",
        "abcd-ef-gh",
        "2026-12-1",
        "2026-12-10T20:30:00",
        "２０２６-12-10",
    ] {
        assert_eq!(parse_datetime(bad), None, "{bad:?}");
    }
    assert_eq!(parse_date("2026-12-10T20:30"), None);
    assert_eq!(parse_date("2025-02-29"), None);
    assert_eq!(parse_date("2024-02-29"), Some(date(2024, 2, 29)));
}

#[test]
fn weekdays_and_day_math() {
    assert_eq!(weekday(date(2026, 12, 10)), 3);
    assert_eq!(weekday_short(weekday(date(2026, 12, 10))), "Thu");
    assert_eq!(weekday_short(weekday(date(1970, 1, 1))), "Thu");
    assert_eq!(weekday_short(weekday(date(2024, 2, 29))), "Thu");
    assert_eq!(weekday_short(weekday(date(2000, 1, 1))), "Sat");
    assert_eq!(add_days(date(2026, 12, 10), 0), date(2026, 12, 10));
    assert_eq!(add_days(date(2026, 12, 10), 22), date(2027, 1, 1));
    assert_eq!(add_days(date(2026, 12, 31), 1), date(2027, 1, 1));
    assert_eq!(add_days(date(2027, 1, 1), -1), date(2026, 12, 31));
    assert_eq!(add_days(date(2024, 2, 28), 1), date(2024, 2, 29));
    assert_eq!(add_days(date(2024, 2, 29), 1), date(2024, 3, 1));
    assert_eq!(add_days(date(2025, 2, 28), 1), date(2025, 3, 1));
    assert_eq!(add_days(date(2026, 1, 31), 1), date(2026, 2, 1));
    assert_eq!(add_days(date(2026, 12, 10), 365), date(2027, 12, 10));
    assert_eq!(date_of(dt(2026, 12, 10, 23, 59)), date(2026, 12, 10));
    assert_eq!(month_short(12), "Dec");
    assert_eq!(month_short(0), "?");
    assert_eq!(fmt_date(date(2026, 12, 10)), "Thu 10 Dec");
}

#[test]
fn place_now_crosses_midnight() {
    // 2026-12-10 19:36:00 UTC.
    assert_eq!(place_now(FETCHED, 0), dt(2026, 12, 10, 19, 36));
    assert_eq!(place_now(FETCHED, 9 * 3600), dt(2026, 12, 11, 4, 36));
    assert_eq!(place_now(FETCHED, -7 * 3600), dt(2026, 12, 10, 12, 36));
    assert_eq!(place_now(FETCHED, -20 * 3600), dt(2026, 12, 9, 23, 36));
    assert_eq!(place_now(FETCHED, 12 * 3600 + 1800), dt(2026, 12, 11, 8, 6));
    assert_eq!(place_now(0, 0), dt(1970, 1, 1, 0, 0));
    assert_eq!(place_now(0, -60), dt(1969, 12, 31, 23, 59));
}

#[test]
fn clock_formats() {
    assert_eq!(fmt_time(dt(2026, 1, 1, 14, 0), true), "14:00");
    assert_eq!(fmt_time(dt(2026, 1, 1, 14, 0), false), "2 PM");
    assert_eq!(fmt_time(dt(2026, 1, 1, 14, 30), false), "2:30 PM");
    assert_eq!(fmt_time(dt(2026, 1, 1, 0, 0), false), "12 AM");
    assert_eq!(fmt_time(dt(2026, 1, 1, 0, 5), false), "12:05 AM");
    assert_eq!(fmt_time(dt(2026, 1, 1, 12, 0), false), "12 PM");
    assert_eq!(fmt_time(dt(2026, 1, 1, 12, 45), false), "12:45 PM");
    assert_eq!(fmt_time(dt(2026, 1, 1, 23, 59), false), "11:59 PM");
    assert_eq!(fmt_time(dt(2026, 1, 1, 0, 0), true), "00:00");
    assert_eq!(fmt_time(dt(2026, 1, 1, 9, 5), true), "09:05");
    assert_eq!(fmt_hour_short(dt(2026, 1, 1, 14, 0), true), "14");
    assert_eq!(fmt_hour_short(dt(2026, 1, 1, 14, 0), false), "2p");
    assert_eq!(fmt_hour_short(dt(2026, 1, 1, 0, 0), false), "12a");
    assert_eq!(fmt_hour_short(dt(2026, 1, 1, 12, 0), false), "12p");
    assert_eq!(fmt_hour_short(dt(2026, 1, 1, 9, 0), true), "09");
}

#[test]
fn ages() {
    assert_eq!(fmt_age(-5), "just now");
    assert_eq!(fmt_age(0), "just now");
    assert_eq!(fmt_age(89), "just now");
    assert_eq!(fmt_age(90), "1 min ago");
    assert_eq!(fmt_age(300), "5 min ago");
    assert_eq!(fmt_age(3599), "59 min ago");
    assert_eq!(fmt_age(3 * 3600 + 100), "3 h ago");
    assert_eq!(fmt_age(86_400), "1 day ago");
    assert_eq!(fmt_age(2 * 86_400 + 5), "2 days ago");
}

#[test]
fn clock_sanity() {
    assert_eq!(SANE_UNIX, 1_704_067_200);
    assert!(!clock_is_set(0));
    assert!(!clock_is_set(SANE_UNIX - 1));
    assert!(clock_is_set(SANE_UNIX));
    assert!(clock_is_set(FETCHED));
}

// ---- cache ----

#[test]
fn cache_round_trip_and_age() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("cache");
    let f = forecast("bergen");
    assert_eq!(cache::load(&dir, &f.place), None);
    cache::save(&dir, &f).unwrap();
    assert_eq!(cache::load(&dir, &f.place), Some(f.clone()));
    assert_eq!(
        cache::file_name(&place("x", 60.39, 5.3242)),
        "60.3900_5.3242.json"
    );
    assert!(!dir
        .join(format!("{}.tmp", cache::file_name(&f.place)))
        .exists());
    assert_eq!(cache::age_secs(&f, FETCHED + 100), 100);
    assert_eq!(cache::age_secs(&f, FETCHED - 100), 0);
    assert!(!cache::is_stale(&f, FETCHED + 3600, 3600));
    assert!(cache::is_stale(&f, FETCHED + 3601, 3600));
    assert!(!cache::is_stale(&f, FETCHED - 50, 10));
    cache::remove(&dir, &f.place);
    assert_eq!(cache::load(&dir, &f.place), None);
    cache::remove(&dir, &f.place);
}

#[test]
fn cache_ignores_bad_files() {
    let d = tempfile::tempdir().unwrap();
    let f = forecast("bergen");
    let path = d.path().join(cache::file_name(&f.place));
    let mut old = f.clone();
    old.version = CACHE_VERSION + 1;
    cache::save(d.path(), &old).unwrap();
    assert_eq!(cache::load(d.path(), &f.place), None);
    std::fs::write(&path, b"{ not json").unwrap();
    assert_eq!(cache::load(d.path(), &f.place), None);
    std::fs::write(&path, vec![b' '; cache::MAX_FILE as usize + 1]).unwrap();
    assert_eq!(cache::load(d.path(), &f.place), None);
}

#[test]
fn cache_prune() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (forecast("bergen"), forecast("tokyo"));
    let mut b = b;
    b.place = place("Tokyo", 35.6895, 139.6917);
    cache::save(d.path(), &a).unwrap();
    cache::save(d.path(), &b).unwrap();
    std::fs::write(d.path().join("junk.json.tmp"), b"x").unwrap();
    std::fs::write(d.path().join("notes.txt"), b"keep").unwrap();
    cache::prune(d.path(), std::slice::from_ref(&a.place));
    assert!(cache::load(d.path(), &a.place).is_some());
    assert!(cache::load(d.path(), &b.place).is_none());
    assert!(!d.path().join("junk.json.tmp").exists());
    assert!(d.path().join("notes.txt").exists());
    cache::prune(&d.path().join("missing"), &[]);
}

// ---- settings ----

#[test]
fn settings_defaults_and_round_trip() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(Settings::load(d.path()), Settings::default());
    let s = Settings::default();
    assert_eq!(
        (s.temp, s.wind, s.precip, s.clock, s.refresh),
        (
            TempUnit::C,
            WindUnit::Kmh,
            PrecipUnit::Mm,
            ClockPref::System,
            RefreshEvery::H1
        )
    );
    assert_eq!(s.refresh.secs(), 3600);
    assert_eq!(RefreshEvery::Off.secs(), 0);
    assert_eq!(RefreshEvery::Min30.secs(), 1800);
    assert_eq!(RefreshEvery::H3.secs(), 10_800);
    assert_eq!(RefreshEvery::H3.next().next(), RefreshEvery::Min30);
    let mut s = Settings {
        temp: TempUnit::F,
        wind: WindUnit::Kn,
        refresh: RefreshEvery::Off,
        ..Settings::default()
    };
    s.add_place(place("A", 1.0, 1.0));
    s.add_place(place("B", 2.0, 2.0));
    s.current = 1;
    let dir = d.path().join("sub");
    s.save(&dir).unwrap();
    assert_eq!(Settings::load(&dir), s);
    assert_eq!(s.current_place().unwrap().name, "B");
}

#[test]
fn settings_tolerate_junk() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("settings.json"), b"{{{").unwrap();
    assert_eq!(Settings::load(d.path()), Settings::default());
    std::fs::write(d.path().join("settings.json"), b"{}").unwrap();
    assert_eq!(Settings::load(d.path()), Settings::default());
    std::fs::write(
        d.path().join("settings.json"),
        br#"{"temp":"F","current":9}"#,
    )
    .unwrap();
    let s = Settings::load(d.path());
    assert_eq!((s.temp, s.current, s.wind), (TempUnit::F, 0, WindUnit::Kmh));
    assert!(s.current_place().is_none());
}

#[test]
fn settings_places() {
    let mut s = Settings::default();
    assert_eq!(s.add_place(place("A", 10.0, 10.0)), Some(0));
    assert_eq!(s.add_place(place("B", 20.0, 20.0)), Some(1));
    assert_eq!(s.add_place(place("A again", 10.005, 9.995)), Some(0));
    assert_eq!(s.places.len(), 2);
    assert_eq!(s.add_place(place("C", 10.02, 10.0)), Some(2));
    // Fill up.
    for i in 3..MAX_PLACES {
        assert_eq!(s.add_place(place("P", 30.0 + i as f64, 0.0)), Some(i));
    }
    assert_eq!(s.add_place(place("Z", -50.0, -50.0)), None);
    assert_eq!(s.places.len(), MAX_PLACES);
    // Removing keeps current on the same place.
    s.current = 2;
    assert!(s.remove_place(0));
    assert_eq!(s.current_place().unwrap().name, "C");
    assert!(s.remove_place(5));
    assert_eq!(s.current_place().unwrap().name, "C");
    s.current = 1;
    assert!(s.remove_place(1));
    assert_eq!(s.current, 1);
    assert!(!s.remove_place(99));
    // Removing the last when current is last.
    let mut t = Settings::default();
    t.add_place(place("A", 1.0, 1.0));
    t.add_place(place("B", 2.0, 2.0));
    t.current = 1;
    t.remove_place(1);
    assert_eq!(t.current, 0);
    t.remove_place(0);
    assert_eq!((t.current, t.current_place()), (0, None));
}

#[test]
fn settings_move_keeps_current() {
    let mk = || {
        let mut s = Settings::default();
        for (i, n) in ["A", "B", "C", "D"].iter().enumerate() {
            s.add_place(place(n, i as f64 * 5.0, 0.0));
        }
        s
    };
    let names = |s: &Settings| s.places.iter().map(|p| p.name.clone()).collect::<String>();
    for cur in 0..4 {
        for (from, to) in [(0, 3), (3, 0), (1, 2), (2, 1), (0, 0), (1, 3), (3, 1)] {
            let mut s = mk();
            s.current = cur;
            let who = s.current_place().unwrap().name.clone();
            assert!(s.move_place(from, to));
            assert_eq!(
                s.current_place().unwrap().name,
                who,
                "cur {cur} {from}->{to} {}",
                names(&s)
            );
        }
    }
    let mut s = mk();
    assert!(s.move_place(0, 3));
    assert_eq!(names(&s), "BCDA");
    assert!(!s.move_place(0, 4));
}

// ---- worker ----

type Responder = Box<dyn Fn(&str) -> Result<Vec<u8>, NetError> + Send + Sync>;

/// A scripted transport: responds by URL substring, counts calls.
struct Fake {
    calls: AtomicUsize,
    respond: Responder,
}

impl Fake {
    fn new(f: impl Fn(&str) -> Result<Vec<u8>, NetError> + Send + Sync + 'static) -> Arc<Fake> {
        Arc::new(Fake {
            calls: AtomicUsize::new(0),
            respond: Box::new(f),
        })
    }
}

impl Transport for Fake {
    fn get(&self, url: &str, _max: usize) -> Result<Vec<u8>, NetError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        (self.respond)(url)
    }
}

fn worker(t: Arc<Fake>, now: i64) -> Worker {
    Worker::new(t, Arc::new(move || now))
}

/// Poll until the worker is idle (or time runs out), collecting everything.
fn drain(w: &Worker) -> Vec<Done> {
    let end = Instant::now() + Duration::from_secs(10);
    let mut out = Vec::new();
    loop {
        out.extend(w.poll());
        if !w.busy() || Instant::now() > end {
            out.extend(w.poll());
            return out;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn bergen() -> Place {
    place("Bergen", 60.39, 5.32)
}

#[test]
fn worker_forecast_ok() {
    let t = Fake::new(|u| {
        assert!(u.contains("latitude=60.3900&longitude=5.3200"), "{u}");
        Ok(fixture("forecast-bergen.json"))
    });
    let w = worker(t.clone(), FETCHED);
    assert!(!w.busy());
    assert!(w.request(Job::Forecast(bergen())));
    let done = drain(&w);
    assert_eq!(done.len(), 1);
    match &done[0] {
        Done::Forecast(p, Ok(f)) => {
            assert_eq!(p.name, "Bergen");
            assert_eq!(f.fetched_unix, FETCHED);
            assert_eq!(f.timezone, "Europe/Oslo");
        }
        other => panic!("{other:?}"),
    }
    assert!(!w.busy());
    assert!(w.poll().is_empty());
}

#[test]
fn worker_errors() {
    let cases: Vec<(NetError, &str)> = vec![
        (
            NetError::Http {
                status: 429,
                reason: None,
            },
            "error 429: too many requests",
        ),
        (NetError::Offline, "No connection. Check Wi-Fi."),
        (NetError::TooLarge, "more data than expected"),
        (NetError::Timeout, "did not answer in time"),
    ];
    for (err, text) in cases {
        let e2 = err.clone();
        let w = worker(Fake::new(move |_| Err(e2.clone())), FETCHED);
        w.request(Job::Forecast(bergen()));
        let done = drain(&w);
        match &done[0] {
            Done::Forecast(_, Err(FetchError::Net(e))) => {
                assert_eq!(e, &err);
                assert!(
                    FetchError::Net(e.clone()).message().contains(text),
                    "{}",
                    e.message()
                );
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn worker_parse_failure_is_api_error() {
    let w = worker(
        Fake::new(|_| Ok(b"<html>captive portal</html>".to_vec())),
        FETCHED,
    );
    w.request(Job::Forecast(bergen()));
    match &drain(&w)[0] {
        Done::Forecast(_, Err(e @ FetchError::Api(ApiError::Parse(_)))) => {
            assert!(!e.message().is_empty())
        }
        other => panic!("{other:?}"),
    }
    let w = worker(
        Fake::new(|_| Ok(fixture("forecast-error-400.json"))),
        FETCHED,
    );
    w.request(Job::Forecast(bergen()));
    match &drain(&w)[0] {
        Done::Forecast(_, Err(FetchError::Api(ApiError::Server(r)))) => {
            assert!(r.contains("Latitude"))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn worker_clock_not_set_skips_network() {
    let t = Fake::new(|_| Ok(fixture("forecast-bergen.json")));
    let w = worker(t.clone(), 0);
    w.request(Job::Forecast(bergen()));
    w.request(Job::Search("Bergen".into()));
    let done = drain(&w);
    assert_eq!(done.len(), 2);
    for d in done {
        match d {
            Done::Forecast(_, Err(FetchError::Net(NetError::ClockNotSet))) => {}
            Done::Search(_, Err(FetchError::Net(NetError::ClockNotSet))) => {}
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(t.calls.load(Ordering::SeqCst), 0);
    assert!(NetError::ClockNotSet.message().contains("clock is not set"));
}

#[test]
fn worker_one_forecast_per_place_in_flight() {
    let gate = Arc::new(Mutex::new(()));
    let g = gate.clone();
    let t = Fake::new(move |_| {
        let _held = g.lock().unwrap();
        Ok(fixture("forecast-bergen.json"))
    });
    let w = worker(t.clone(), FETCHED);
    let hold = gate.lock().unwrap();
    assert!(w.request(Job::Forecast(bergen())));
    assert!(!w.request(Job::Forecast(bergen())));
    assert!(w.busy());
    // A different place is fine.
    assert!(w.request(Job::Forecast(place("Tokyo", 35.69, 139.69))));
    drop(hold);
    let done = drain(&w);
    assert_eq!(done.len(), 2);
    assert_eq!(t.calls.load(Ordering::SeqCst), 2);
    // After completion the same place can be requested again.
    assert!(w.request(Job::Forecast(bergen())));
    assert_eq!(drain(&w).len(), 1);
}

#[test]
fn worker_search_ok_and_empty() {
    let w = worker(
        Fake::new(|u| {
            assert!(u.contains("name=Bergen&"), "{u}");
            Ok(fixture("geo-bergen.json"))
        }),
        FETCHED,
    );
    w.request(Job::Search("Bergen".into()));
    match &drain(&w)[0] {
        Done::Search(q, Ok(r)) => {
            assert_eq!(q, "Bergen");
            assert_eq!(r[0].name, "Bergen");
        }
        other => panic!("{other:?}"),
    }
    let t = Fake::new(|_| Ok(fixture("geo-none.json")));
    let w = worker(t.clone(), FETCHED);
    w.request(Job::Search("zzzz".into()));
    assert!(matches!(&drain(&w)[0], Done::Search(_, Ok(r)) if r.is_empty()));
    w.request(Job::Search("   ".into()));
    assert!(matches!(&drain(&w)[0], Done::Search(_, Ok(r)) if r.is_empty()));
    assert_eq!(t.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn worker_search_supersession() {
    let t = Fake::new(|u| {
        if u.contains("name=slow&") {
            std::thread::sleep(Duration::from_millis(300));
            Ok(fixture("geo-springfield.json"))
        } else {
            Ok(fixture("geo-bergen.json"))
        }
    });
    let w = worker(t, FETCHED);
    w.request(Job::Search("slow".into()));
    w.request(Job::Search("fast".into()));
    let mut done = drain(&w);
    // The old search finishes after the new one; its result must never surface.
    std::thread::sleep(Duration::from_millis(500));
    done.extend(w.poll());
    assert_eq!(done.len(), 1, "{done:?}");
    assert!(matches!(&done[0], Done::Search(q, Ok(_)) if q == "fast"));
    assert!(!w.busy());
}
