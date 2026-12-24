//! Drives the weather UI headless on the sim platform with a fixture transport and a fixed clock.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rosie_app::rosie_platform::sim::{headless_in, SimHandle};
use rosie_app::rosie_platform::{Event, Key, TouchPhase, WifiState};
use rosie_app::rosie_ui::gesture::Dir;
use rosie_app::rosie_ui::widget::El;
use rosie_app::{run_with, AppEnv, Ctx, Flow, RosieApp, TypedKey};
use rosie_weather::api::parse_forecast;
use rosie_weather::cache;
use rosie_weather::model::Place;
use rosie_weather::net::{NetError, Worker};
use rosie_weather::settings::Settings;
use rosie_weather::ui::demo::{fixture_dir, FixtureTransport, DEMO_NOW, FIXTURES_FETCHED};
use rosie_weather::ui::{Msg, Screen, WeatherApp};
use rosie_weather::units::{TempUnit, WindUnit};

const NOW: i64 = DEMO_NOW;

fn tap(x: i32, y: i32, t: &mut u64) -> Vec<Vec<Event>> {
    *t += 400;
    let e = |phase, time_ms| {
        vec![Event::Touch {
            id: 0,
            phase,
            x,
            y,
            time_ms,
        }]
    };
    vec![e(TouchPhase::Down, *t), e(TouchPhase::Up, *t + 60)]
}

fn key(k: Key, t: &mut u64) -> Vec<Vec<Event>> {
    *t += 400;
    vec![vec![Event::Key {
        key: k,
        down: true,
        time_ms: *t,
    }]]
}

/// Let virtual time pass (the tick fires) with a tap in a dead spot.
fn pause(t: &mut u64) -> Vec<Vec<Event>> {
    *t += 1500;
    tap(5, 700, t)
}

fn env_for(root: &Path) -> AppEnv {
    let r = root.to_string_lossy().to_string();
    let d = root.join("data").to_string_lossy().to_string();
    AppEnv::from_lookup(move |k| match k {
        "ROSIE_SIM_ROOT" => Some(r.clone()),
        "ROSIE_APP_DATA" => Some(d.clone()),
        "ROSIE_PLATFORM" => Some("sim".into()),
        _ => None,
    })
}

fn place(name: &str, lat: f64, lon: f64) -> Place {
    Place {
        id: 1,
        name: name.into(),
        region: "Somewhere".into(),
        country_code: "XX".into(),
        lat,
        lon,
        timezone: String::new(),
    }
}
fn bergen() -> Place {
    place("Bergen", 60.39299, 5.32415)
}
fn phoenix() -> Place {
    place("Phoenix", 33.4484, -112.074)
}

/// Settings and caches in `<root>/data`; each cache is (place, fixture name, fetched time).
fn seed(root: &Path, places: &[Place], caches: &[(&Place, &str, i64)]) {
    let data = root.join("data");
    let s = Settings {
        places: places.to_vec(),
        ..Settings::default()
    };
    s.save(&data).unwrap();
    for (p, name, fetched) in caches {
        let bytes = std::fs::read(fixture_dir().join(format!("forecast-{name}.json"))).unwrap();
        cache::save(
            &data.join("cache"),
            &parse_forecast(&bytes, p, *fetched).unwrap(),
        )
        .unwrap();
    }
}

fn load_settings(root: &Path) -> Settings {
    Settings::load(&root.join("data"))
}
fn load_cache(root: &Path, p: &Place) -> Option<rosie_weather::model::Forecast> {
    cache::load(&root.join("data/cache"), p)
}

/// The app wrapped so a test can look at its state after `run_with` consumed it.
struct Spy {
    app: WeatherApp,
    seen: Rc<RefCell<Seen>>,
}

#[derive(Default)]
struct Seen {
    status: String,
    screen: Option<Screen>,
    views: usize,
}

impl RosieApp for Spy {
    type Msg = Msg;
    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        let mut s = self.seen.borrow_mut();
        s.status = self.app.status_text();
        s.screen = Some(self.app.screen());
        s.views += 1;
        drop(s);
        self.app.view(cx)
    }
    fn update(&mut self, m: Msg, cx: &mut Ctx) -> Flow {
        self.app.update(m, cx)
    }
    fn key(&mut self, k: Key, cx: &mut Ctx) -> Option<Msg> {
        self.app.key(k, cx)
    }
    fn swipe(&mut self, d: Dir, cx: &mut Ctx) -> Option<Msg> {
        self.app.swipe(d, cx)
    }
    fn typed(&mut self, k: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        self.app.typed(k, cx)
    }
    fn devices_changed(&mut self, k: u8, p: u8, cx: &mut Ctx) -> Option<Msg> {
        self.app.devices_changed(k, p, cx)
    }
    fn tick(&mut self, cx: &mut Ctx) -> Option<Msg> {
        self.app.tick(cx)
    }
    fn tick_every(&self) -> Option<Duration> {
        self.app.tick_every()
    }
}

struct Run {
    calls: Arc<Mutex<Vec<String>>>,
    seen: Rc<RefCell<Seen>>,
    h: SimHandle,
}

struct Setup {
    transport_fail: Option<NetError>,
    now: i64,
    wifi_off: bool,
    demo: Option<&'static str>,
    screen: Option<Screen>,
}

impl Default for Setup {
    fn default() -> Self {
        Setup {
            transport_fail: None,
            now: NOW,
            wifi_off: false,
            demo: None,
            screen: None,
        }
    }
}

fn run(root: &Path, setup: Setup, script: Vec<Vec<Event>>) -> Run {
    let env = env_for(root);
    std::fs::create_dir_all(root.join("data")).unwrap();
    let mut t = FixtureTransport::new(fixture_dir());
    if let Some(e) = setup.transport_fail {
        t = t.failing(e);
    }
    let calls = t.calls();
    let now = setup.now;
    let worker = Worker::new(Arc::new(t), Arc::new(move || now));
    let mut app = WeatherApp::new(&env, worker, Arc::new(move || now));
    if let Some(q) = setup.demo {
        app.demo_search(q);
    }
    if let Some(s) = setup.screen {
        app.demo_screen(s);
        app.demo_keyboard(false);
    }
    let seen = Rc::new(RefCell::new(Seen::default()));
    let (p, h) = headless_in(root);
    if setup.wifi_off {
        let mut st = h.borrow_mut();
        st.wifi.enabled = false;
        st.wifi.state = WifiState::Off;
    }
    h.borrow_mut().script = script.into();
    let code = run_with(
        Spy {
            app,
            seen: seen.clone(),
        },
        p,
        env,
    )
    .unwrap();
    assert_eq!(code, 0);
    Run { calls, seen, h }
}

fn forecast_calls(r: &Run) -> usize {
    r.calls
        .lock()
        .unwrap()
        .iter()
        .filter(|u| u.contains("/v1/forecast"))
        .count()
}

fn dark_pixels(h: &SimHandle, x0: usize, y0: usize, w: usize, hgt: usize) -> usize {
    let st = h.borrow();
    let mut n = 0;
    for y in y0..y0 + hgt {
        for x in x0..x0 + w {
            if st.screen[y * 825 + x] < 100 {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn fresh_cache_shows_on_the_first_frame_without_a_request() {
    let root = tempfile::tempdir().unwrap();
    seed(
        root.path(),
        &[bergen()],
        &[(&bergen(), "bergen", NOW - 600)],
    );
    let mut t = 1000;
    let mut s = vec![];
    s.extend(tap(5, 700, &mut t)); // before the first tick
    let r = run(root.path(), Setup::default(), s);
    assert!(
        r.calls.lock().unwrap().is_empty(),
        "no request for a fresh forecast"
    );
    assert_eq!(r.seen.borrow().status, "Updated 10 min ago");
    // The hero glyph (rain cloud) is on screen.
    assert!(dark_pixels(&r.h, 50, 390, 140, 160) > 300);
}

#[test]
fn stale_cache_triggers_one_fetch_and_is_rewritten() {
    let root = tempfile::tempdir().unwrap();
    let old = NOW - 2 * 3600;
    seed(root.path(), &[bergen()], &[(&bergen(), "bergen", old)]);
    assert_eq!(
        load_cache(root.path(), &bergen()).unwrap().fetched_unix,
        old
    );
    let mut t = 1000;
    let mut s = vec![];
    for _ in 0..4 {
        s.extend(pause(&mut t));
    }
    let r = run(root.path(), Setup::default(), s);
    assert_eq!(forecast_calls(&r), 1);
    assert_eq!(
        load_cache(root.path(), &bergen()).unwrap().fetched_unix,
        NOW
    );
    assert_eq!(r.seen.borrow().status, "Updated just now");
}

#[test]
fn no_cache_fetches_and_shows_the_forecast() {
    let root = tempfile::tempdir().unwrap();
    seed(root.path(), &[phoenix()], &[]);
    let mut t = 1000;
    let s = pause(&mut t);
    let r = run(root.path(), Setup::default(), s);
    assert_eq!(forecast_calls(&r), 1);
    let f = load_cache(root.path(), &phoenix()).expect("cached");
    assert_eq!(f.fetched_unix, NOW);
    assert!(dark_pixels(&r.h, 50, 390, 140, 160) > 300);
}

#[test]
fn page_keys_switch_places_and_remember_it() {
    let root = tempfile::tempdir().unwrap();
    seed(
        root.path(),
        &[bergen(), phoenix()],
        &[
            (&bergen(), "bergen", NOW - 60),
            (&phoenix(), "phoenix", NOW - 60),
        ],
    );
    let mut t = 1000;
    let mut s = vec![];
    s.extend(key(Key::PageForward, &mut t));
    s.extend(pause(&mut t));
    let r = run(root.path(), Setup::default(), s);
    assert_eq!(load_settings(root.path()).current, 1);
    assert!(
        r.calls.lock().unwrap().is_empty(),
        "fresh caches need no request"
    );

    let mut t = 1000;
    let mut s = vec![];
    s.extend(key(Key::PageBack, &mut t));
    run(root.path(), Setup::default(), s);
    assert_eq!(load_settings(root.path()).current, 0);
}

#[test]
fn search_by_keyboard_then_tap_a_result_adds_and_selects_it() {
    let root = tempfile::tempdir().unwrap();
    seed(
        root.path(),
        &[phoenix()],
        &[(&phoenix(), "phoenix", NOW - 60)],
    );
    let mut t = 1000;
    let mut s = vec![];
    s.extend(pause(&mut t));
    // Places button, then Add place.
    s.extend(tap(160, 285, &mut t));
    s.extend(tap(412, 1150, &mut t));
    // Keyboard: b e r g e n, then Search.
    for (x, y) in [
        (449, 1062),
        (229, 906),
        (302, 906),
        (412, 984),
        (229, 906),
        (522, 1062),
        (701, 1139),
    ] {
        s.extend(tap(x, y, &mut t));
    }
    s.extend(pause(&mut t));
    s.extend(tap(300, 237, &mut t)); // the first result
    s.extend(pause(&mut t));
    let r = run(root.path(), Setup::default(), s);
    let urls = r.calls.lock().unwrap().clone();
    assert!(
        urls.iter()
            .any(|u| u.contains("geocoding") && u.contains("name=bergen")),
        "{urls:?}"
    );
    let st = load_settings(root.path());
    assert_eq!(st.places.len(), 2, "{:?}", st.places);
    assert_eq!(st.places[1].name, "Bergen");
    assert_eq!(st.current, 1);
    assert_eq!(r.seen.borrow().screen, Some(Screen::Forecast));
    // Its forecast was requested and cached.
    assert!(load_cache(root.path(), &st.places[1]).is_some());
}

/// A USB keyboard types the place name (the owner found keys did nothing in apps that
/// only had the on-screen keyboard).
#[test]
fn search_by_usb_keyboard() {
    let root = tempfile::tempdir().unwrap();
    seed(
        root.path(),
        &[phoenix()],
        &[(&phoenix(), "phoenix", NOW - 60)],
    );
    let mut t = 1000;
    let mut s = vec![vec![Event::Devices {
        keyboards: 1,
        pointers: 0,
        time_ms: t,
    }]];
    s.extend(pause(&mut t));
    s.extend(tap(160, 285, &mut t)); // Places
    s.extend(tap(412, 1150, &mut t)); // Add place
    let mods = Default::default();
    for (code, ch) in [
        (48, Some('b')),
        (18, Some('e')),
        (19, Some('r')),
        (34, Some('g')),
        (18, Some('e')),
        (49, Some('n')),
        (28, None),
    ] {
        t += 100;
        s.push(vec![Event::Typed {
            code,
            down: true,
            repeat: false,
            mods,
            ch,
            time_ms: t,
        }]);
        s.push(vec![Event::Typed {
            code,
            down: false,
            repeat: false,
            mods,
            ch: None,
            time_ms: t + 20,
        }]);
    }
    s.extend(pause(&mut t));
    let r = run(root.path(), Setup::default(), s);
    let urls = r.calls.lock().unwrap().clone();
    assert!(
        urls.iter()
            .any(|u| u.contains("geocoding") && u.contains("name=bergen")),
        "{urls:?}"
    );
}

#[test]
fn not_found_search_says_so_and_adds_nothing() {
    let root = tempfile::tempdir().unwrap();
    seed(root.path(), &[bergen()], &[(&bergen(), "bergen", NOW - 60)]);
    let mut t = 1000;
    let s = pause(&mut t);
    let r = run(
        root.path(),
        Setup {
            demo: Some("Xqzzqyvv"),
            ..Setup::default()
        },
        s,
    );
    assert_eq!(r.seen.borrow().screen, Some(Screen::Search));
    assert_eq!(load_settings(root.path()).places.len(), 1);
    assert_eq!(r.calls.lock().unwrap().len(), 1);
}

#[test]
fn settings_rows_cycle_and_persist() {
    let root = tempfile::tempdir().unwrap();
    seed(root.path(), &[bergen()], &[(&bergen(), "bergen", NOW - 60)]);
    let mut t = 1000;
    let mut s = vec![];
    s.extend(pause(&mut t));
    s.extend(tap(660, 285, &mut t)); // Settings
    s.extend(tap(400, 147, &mut t)); // Temperature -> F
    s.extend(tap(400, 219, &mut t)); // Wind -> mph
    s.extend(tap(400, 445, &mut t)); // Refresh automatically -> next
    run(root.path(), Setup::default(), s);
    let st = load_settings(root.path());
    assert_eq!(st.temp, TempUnit::F);
    assert_eq!(st.wind, WindUnit::Mph);
    assert_ne!(st.refresh, Settings::default().refresh);
}

#[test]
fn wifi_off_makes_no_request_and_says_so_then_turning_it_on_fetches() {
    let root = tempfile::tempdir().unwrap();
    seed(
        root.path(),
        &[bergen()],
        &[(&bergen(), "bergen", NOW - 3 * 3600)],
    );
    let mut t = 1000;
    let s = pause(&mut t);
    let r = run(
        root.path(),
        Setup {
            wifi_off: true,
            ..Setup::default()
        },
        s,
    );
    assert!(r.calls.lock().unwrap().is_empty());
    assert_eq!(
        r.seen.borrow().status,
        "Wi-Fi is off. Showing the forecast from 3 h ago."
    );
    assert!(!r.h.borrow().wifi.enabled);

    // The button turns Wi-Fi on and the forecast follows.
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(412, 397, &mut t));
    s.extend(pause(&mut t));
    let r = run(
        root.path(),
        Setup {
            wifi_off: true,
            ..Setup::default()
        },
        s,
    );
    assert!(r.h.borrow().wifi.enabled);
    assert_eq!(forecast_calls(&r), 1);
    assert_eq!(
        load_cache(root.path(), &bergen()).unwrap().fetched_unix,
        NOW
    );
}

#[test]
fn clock_not_set_makes_no_request() {
    let root = tempfile::tempdir().unwrap();
    seed(root.path(), &[bergen()], &[]);
    let mut t = 1000;
    let s = pause(&mut t);
    let r = run(
        root.path(),
        Setup {
            now: 0,
            ..Setup::default()
        },
        s,
    );
    assert!(r.calls.lock().unwrap().is_empty());
    assert!(
        r.seen.borrow().status.contains("clock is not set"),
        "{}",
        r.seen.borrow().status
    );
}

#[test]
fn http_429_keeps_the_cache_and_says_why() {
    let root = tempfile::tempdir().unwrap();
    let old = NOW - 2 * 3600;
    seed(root.path(), &[bergen()], &[(&bergen(), "bergen", old)]);
    let mut t = 1000;
    let mut s = vec![];
    s.extend(pause(&mut t));
    s.extend(pause(&mut t));
    let r = run(
        root.path(),
        Setup {
            transport_fail: Some(NetError::Http {
                status: 429,
                reason: None,
            }),
            ..Setup::default()
        },
        s,
    );
    assert_eq!(forecast_calls(&r), 1, "no retry within five minutes");
    assert_eq!(
        load_cache(root.path(), &bergen()).unwrap().fetched_unix,
        old
    );
    let status = r.seen.borrow().status.clone();
    assert!(
        status.contains("429") && status.contains("Showing the forecast from 2 h ago"),
        "{status}"
    );
}

#[test]
fn manual_refresh_is_limited_to_once_a_minute() {
    let root = tempfile::tempdir().unwrap();
    seed(root.path(), &[bergen()], &[(&bergen(), "bergen", NOW - 60)]);
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(412, 285, &mut t)); // Refresh
    s.extend(pause(&mut t));
    s.extend(tap(412, 285, &mut t)); // again, at once
    let r = run(root.path(), Setup::default(), s);
    assert_eq!(forecast_calls(&r), 1);
    assert_eq!(r.seen.borrow().status, "Up to date");
}

#[test]
fn removing_a_place_asks_first_and_deletes_its_cache() {
    let root = tempfile::tempdir().unwrap();
    seed(
        root.path(),
        &[phoenix(), bergen()],
        &[
            (&phoenix(), "phoenix", NOW - 60),
            (&bergen(), "bergen", NOW - 60),
        ],
    );
    let mut t = 1000;
    let mut s = vec![];
    s.extend(tap(160, 285, &mut t)); // Places
    s.extend(tap(757, 262, &mut t)); // trash on the second row
    s.extend(tap(412, 356, &mut t)); // Remove
    let r = run(root.path(), Setup::default(), s);
    let st = load_settings(root.path());
    assert_eq!(st.places.len(), 1);
    assert_eq!(st.places[0].name, "Phoenix");
    assert!(load_cache(root.path(), &bergen()).is_none());
    assert!(load_cache(root.path(), &phoenix()).is_some());
    assert_eq!(r.seen.borrow().screen, Some(Screen::Places));
    let _ = FIXTURES_FETCHED;
}
