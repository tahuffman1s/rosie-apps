//! Demo scenes for screenshots and tests: `WEATHER_DEMO=<scene>` builds the app on a fixture
//! transport (files from `tests/fixtures`, no network) and a fixed clock.
//!
//! Scenes: sunny, rain, snow, snow-night, night, days, places, search, search-kb, notfound,
//! settings, confirm, offline, nocache, clock, error, empty, h12.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rosie_app::AppEnv;

use super::{Screen, Tab, WeatherApp};
use crate::api::parse_forecast;
use crate::cache;
use crate::model::Place;
use crate::net::{NetError, Transport, Worker};
use crate::settings::Settings;
use crate::units::{ClockPref, PrecipUnit, TempUnit, WindUnit};

/// When the fixtures were fetched (2026-12-10 19:36 UTC).
pub const FIXTURES_FETCHED: i64 = 1_796_931_360;
/// The demo clock: twenty minutes later.
pub const DEMO_NOW: i64 = FIXTURES_FETCHED + 1200;

/// The fixture directory baked in at build time.
pub fn fixture_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"))
}

/// Serves fixture files for the two Open-Meteo requests; records every URL it was asked for.
pub struct FixtureTransport {
    dir: PathBuf,
    fail: Option<NetError>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl FixtureTransport {
    pub fn new(dir: PathBuf) -> FixtureTransport {
        FixtureTransport {
            dir,
            fail: None,
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }
    /// Every request fails with `e`.
    pub fn failing(mut self, e: NetError) -> FixtureTransport {
        self.fail = Some(e);
        self
    }
    /// The URLs asked for so far (shared: keep a clone before handing the transport away).
    pub fn calls(&self) -> Arc<Mutex<Vec<String>>> {
        self.calls.clone()
    }
}

const FORECASTS: [(&str, f64, f64); 5] = [
    ("phoenix", 33.4484, -112.074),
    ("bergen", 60.39299, 5.32415),
    ("yellowknife", 62.456, -114.35255),
    ("helsinki", 60.16952, 24.93545),
    ("tokyo", 35.6895, 139.69171),
];

fn query_value(url: &str, key: &str) -> Option<String> {
    let q = url.split('?').nth(1)?;
    q.split('&')
        .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
        .map(str::to_string)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Transport for FixtureTransport {
    fn get(&self, url: &str, _max: usize) -> Result<Vec<u8>, NetError> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(url.to_string());
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        let file = if url.contains("geocoding") {
            let q = percent_decode(&query_value(url, "name").unwrap_or_default()).to_lowercase();
            let f = if q.contains("springfield") {
                "geo-springfield.json"
            } else if q.contains("bergen") {
                "geo-bergen.json"
            } else if q.contains("paulo") {
                "geo-saopaulo.json"
            } else {
                "geo-none.json"
            };
            f.to_string()
        } else {
            let lat: f64 = query_value(url, "latitude")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let lon: f64 = query_value(url, "longitude")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let name = FORECASTS
                .iter()
                .find(|(_, la, lo)| (la - lat).abs() < 0.05 && (lo - lon).abs() < 0.05)
                .map_or("bergen", |t| t.0);
            format!("forecast-{name}.json")
        };
        std::fs::read(self.dir.join(&file)).map_err(|e| NetError::Other(format!("{file}: {e}")))
    }
}

fn place(name: &str) -> Place {
    let (id, region, cc, tz) = match name {
        "phoenix" => (5308655, "Arizona, United States", "US", "America/Phoenix"),
        "bergen" => (3161732, "Vestland, Norway", "NO", "Europe/Oslo"),
        "yellowknife" => (
            6185377,
            "Northwest Territories, Canada",
            "CA",
            "America/Edmonton",
        ),
        "helsinki" => (658225, "Uusimaa, Finland", "FI", "Europe/Helsinki"),
        _ => (1850144, "Tokyo, Japan", "JP", "Asia/Tokyo"),
    };
    let (_, lat, lon) = FORECASTS
        .iter()
        .find(|t| t.0 == name)
        .copied()
        .unwrap_or(("tokyo", 35.6895, 139.69171));
    let title: String = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + &name[1..])
        .unwrap_or_default();
    Place {
        id,
        name: title,
        region: region.into(),
        country_code: cc.into(),
        lat,
        lon,
        timezone: tz.into(),
    }
}

/// Write the cache file of a place from its fixture, fetched at `fetched`.
fn seed_cache(data: &std::path::Path, name: &str, fetched: i64) {
    let Ok(bytes) = std::fs::read(fixture_dir().join(format!("forecast-{name}.json"))) else {
        return;
    };
    if let Ok(f) = parse_forecast(&bytes, &place(name), fetched) {
        let _ = cache::save(&data.join("cache"), &f);
    }
}

/// Build the app for a scene (unknown names give the sunny scene).
pub fn scene(env: &AppEnv, scene: &str) -> WeatherApp {
    let mut now = DEMO_NOW;
    let mut fetched = FIXTURES_FETCHED;
    let mut s = Settings::default();
    let mut caches: Vec<&str> = Vec::new();
    let (mut wifi_off, mut fail, mut tab, mut search, mut screen, mut kb) =
        (false, None, Tab::Now, None, None, false);
    let one = |s: &mut Settings, c: &mut Vec<&'static str>, n: &'static str| {
        s.places = vec![place(n)];
        c.push(n);
    };
    match scene {
        "rain" => one(&mut s, &mut caches, "bergen"),
        "snow" => one(&mut s, &mut caches, "yellowknife"),
        "snow-night" => one(&mut s, &mut caches, "helsinki"),
        "night" => one(&mut s, &mut caches, "tokyo"),
        "days" => {
            one(&mut s, &mut caches, "bergen");
            tab = Tab::Days;
        }
        "places" => {
            s.places = ["phoenix", "bergen", "yellowknife", "helsinki", "tokyo"]
                .iter()
                .map(|n| place(n))
                .collect();
            s.current = 1;
            caches = vec!["phoenix", "bergen", "yellowknife", "helsinki", "tokyo"];
            screen = Some(Screen::Places);
        }
        "search" | "search-kb" | "notfound" => {
            one(&mut s, &mut caches, "bergen");
            s.places.push(place("phoenix"));
            caches.push("phoenix");
            match scene {
                "search" => search = Some("Springfield"),
                "notfound" => search = Some("Xqzzqyvv"),
                _ => {
                    screen = Some(Screen::Search);
                    kb = true;
                }
            }
        }
        "confirm" => {
            s.places = ["phoenix", "bergen"].iter().map(|n| place(n)).collect();
            caches = vec!["phoenix", "bergen"];
            screen = Some(Screen::Confirm(1));
        }
        "settings" => {
            one(&mut s, &mut caches, "bergen");
            screen = Some(Screen::Settings);
        }
        "offline" => {
            one(&mut s, &mut caches, "bergen");
            fetched = now - 3 * 3600;
            wifi_off = true;
        }
        "nocache" => {
            s.places = vec![place("bergen")];
            wifi_off = true;
        }
        "clock" => {
            s.places = vec![place("bergen")];
            now = 0;
        }
        "error" => {
            one(&mut s, &mut caches, "bergen");
            fetched = now - 2 * 3600;
            fail = Some(NetError::Http {
                status: 429,
                reason: None,
            });
        }
        "empty" => {}
        "h12" => {
            one(&mut s, &mut caches, "phoenix");
            s.clock = ClockPref::H12;
            s.temp = TempUnit::F;
            s.wind = WindUnit::Mph;
            s.precip = PrecipUnit::In;
        }
        _ => one(&mut s, &mut caches, "phoenix"),
    }
    let _ = s.save(&env.data);
    for c in caches {
        seed_cache(&env.data, c, fetched);
    }
    let mut t = FixtureTransport::new(fixture_dir());
    if let Some(e) = fail {
        t = t.failing(e);
    }
    let worker = Worker::new(Arc::new(t), Arc::new(move || now));
    let mut app = WeatherApp::new(env, worker, Arc::new(move || now));
    app.demo_tab(tab);
    if wifi_off {
        app.demo_wifi_off();
    }
    if let Some(sc) = screen {
        app.demo_screen(sc);
        app.demo_keyboard(kb);
    }
    if let Some(q) = search {
        app.demo_search(q);
    }
    app
}
