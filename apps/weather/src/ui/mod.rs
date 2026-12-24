//! The Rosie UI of the weather app: forecast (now / 10 days), places, search and settings.
//! State and the fetch policy live here; `views` builds widgets, `widgets` draws the chart.

pub mod demo;
mod views;
pub mod widgets;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rosie_app::rosie_platform::{Key, WifiState};
use rosie_app::rosie_ui::gesture::Dir;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::widget::{El, KeyPress, KeyboardState, PageSink};
use rosie_app::{AppEnv, Ctx, Flow, RosieApp, TypedKey};

use crate::cache;
use crate::icons::GlyphCache;
use crate::model::{Forecast, Place};
use crate::net::{system_unix, Done, FetchError, Job, NetError, UreqTransport, Worker};
use crate::settings::Settings;
use crate::time::{clock_is_set, fmt_age};

/// Seconds an automatic fetch waits after the last attempt for a place (success or failure).
const RETRY_SECS: i64 = 300;
/// Least seconds between manual refreshes of one place.
const MANUAL_GAP_SECS: i64 = 60;
/// A forecast this old (seconds) is refreshed on start and when switching to it.
const STALE_SECS: i64 = 1800;
/// Tick interval (ms) while a request runs or Wi-Fi is awaited, and otherwise.
const FAST_MS: u64 = 300;
const IDLE_MS: u64 = 1000;
/// How long after "Turn on Wi-Fi" a disconnected radio counts as still connecting.
const WIFI_WAIT_SECS: i64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Forecast,
    Places,
    /// Asking whether to remove the place at this index.
    Confirm(usize),
    Search,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Now,
    Days,
}

/// Why the network cannot be used right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Net {
    Usable,
    /// The Wi-Fi radio is off.
    Off,
    /// Connecting or getting an address.
    Waiting,
    /// On, but not joined to a network.
    Down,
}

/// Where a place search stands.
#[derive(Clone, Debug)]
pub enum Phase {
    Idle,
    Searching(String),
    Results(String, Vec<Place>),
    Failed(String, FetchError),
    /// Wanted to search but the network is not usable yet.
    WaitNet(String, Net),
}

pub struct Search {
    pub query: String,
    pub cursor: usize,
    pub kb: KeyboardState,
    pub kb_open: bool,
    pub phase: Phase,
    pub from_places: bool,
}

impl Search {
    fn new() -> Search {
        Search {
            query: String::new(),
            cursor: 0,
            kb: KeyboardState::default(),
            kb_open: true,
            phase: Phase::Idle,
            from_places: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Close,
    Back,
    Tab(usize),
    PrevPlace,
    NextPlace,
    OpenPlaces,
    Refresh,
    OpenSettings,
    WifiOn,
    /// The state changed in a tick.
    Changed,
    PagePrev,
    PageNext,
    SelectPlace(usize),
    MoveUp(usize),
    AskRemove(usize),
    ConfirmRemove(usize),
    AddPlace,
    Key(KeyPress),
    /// Redraw as is (a USB keyboard was plugged in or out: the on-screen keyboard shows or hides).
    Redraw,
    FocusField(usize),
    RunSearch,
    PickResult(usize),
    CycleTemp,
    CycleWind,
    CyclePrecip,
    CycleClock,
    CycleRefresh,
}

/// Things only the demo scenes need at the first tick (they have no `Ctx` before it).
#[derive(Default)]
pub struct DemoStart {
    pub wifi_off: bool,
    pub search: Option<String>,
}

pub struct WeatherApp {
    data: PathBuf,
    cache_dir: PathBuf,
    settings: Settings,
    worker: Worker,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    glyphs: Rc<RefCell<GlyphCache>>,
    /// Sim: wait for the worker inside a tick (the sim's clock is virtual, threads are not).
    sim: bool,
    /// Forecasts read from the cache or fetched; `None` = looked, nothing there.
    forecasts: HashMap<String, Option<Forecast>>,
    errors: HashMap<String, FetchError>,
    last_try: HashMap<String, i64>,
    in_flight: HashSet<String>,
    screen: Screen,
    tab: Tab,
    started: bool,
    /// The start (or place switch) check is still to be made.
    start_pending: bool,
    /// A manual refresh waits for the network.
    forced: bool,
    /// A fetch is wanted but the network cannot be used.
    blocked: Option<Net>,
    wifi_wait_until: i64,
    notice: Option<String>,
    sig: String,
    page: usize,
    sink: PageSink,
    search: Search,
    demo: DemoStart,
}

fn key_of(p: &Place) -> String {
    cache::file_name(p)
}

impl WeatherApp {
    /// Loads the settings and the current place's cache (JSON files only; no network).
    pub fn new(
        env: &AppEnv,
        worker: Worker,
        now: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> WeatherApp {
        let data = env.data.clone();
        let settings = Settings::load(&data);
        let mut app = WeatherApp {
            cache_dir: data.join("cache"),
            data,
            settings,
            worker,
            now,
            glyphs: Rc::new(RefCell::new(GlyphCache::new())),
            sim: env.platform == "sim",
            forecasts: HashMap::new(),
            errors: HashMap::new(),
            last_try: HashMap::new(),
            in_flight: HashSet::new(),
            screen: Screen::Forecast,
            tab: Tab::Now,
            started: false,
            start_pending: true,
            forced: false,
            blocked: None,
            wifi_wait_until: 0,
            notice: None,
            sig: String::new(),
            page: 0,
            sink: Rc::new(std::cell::Cell::new(None)),
            search: Search::new(),
            demo: DemoStart::default(),
        };
        if let Some(p) = app.settings.current_place().cloned() {
            app.ensure_loaded(&p);
        }
        app
    }

    /// The real transport and the system clock.
    pub fn from_env(env: &AppEnv) -> WeatherApp {
        WeatherApp::new(
            env,
            Worker::new(Arc::new(UreqTransport::new()), Arc::new(system_unix)),
            Arc::new(system_unix),
        )
    }

    // ---------------------------------------------------------- accessors (tests)

    pub fn screen(&self) -> Screen {
        self.screen
    }
    pub fn tab(&self) -> Tab {
        self.tab
    }
    pub fn settings(&self) -> &Settings {
        &self.settings
    }
    /// The forecast shown for the current place, if any.
    pub fn forecast(&self) -> Option<&Forecast> {
        let p = self.settings.current_place()?;
        self.forecasts.get(&key_of(p))?.as_ref()
    }
    /// The status line text of the forecast screen.
    pub fn status_text(&self) -> String {
        match self.settings.current_place() {
            Some(p) if self.forecast_of(p).is_none() => self.no_forecast_parts(p).0,
            _ => self.status_line().0,
        }
    }
    pub fn search_phase(&self) -> &Phase {
        &self.search.phase
    }

    // ---------------------------------------------------------- demo hooks

    /// Open the search screen with `query` typed and run it at the first tick.
    pub fn demo_search(&mut self, query: &str) {
        self.screen = Screen::Search;
        self.search.query = query.to_string();
        self.search.cursor = query.chars().count();
        self.search.kb_open = false;
        self.demo.search = Some(query.to_string());
    }
    pub fn demo_wifi_off(&mut self) {
        self.demo.wifi_off = true;
    }
    pub fn demo_tab(&mut self, tab: Tab) {
        self.tab = tab;
    }
    pub fn demo_screen(&mut self, screen: Screen) {
        self.screen = screen;
    }
    pub fn demo_keyboard(&mut self, open: bool) {
        self.search.kb_open = open;
    }

    // ---------------------------------------------------------- data

    fn now(&self) -> i64 {
        (self.now)()
    }

    fn ensure_loaded(&mut self, p: &Place) {
        let k = key_of(p);
        if !self.forecasts.contains_key(&k) {
            let f = cache::load(&self.cache_dir, p);
            self.forecasts.insert(k, f);
        }
    }

    fn forecast_of(&self, p: &Place) -> Option<&Forecast> {
        self.forecasts.get(&key_of(p))?.as_ref()
    }

    fn save_settings(&self) {
        let _ = self.settings.save(&self.data);
    }

    fn current_key(&self) -> Option<String> {
        self.settings.current_place().map(key_of)
    }

    /// Show another place: its cache at once, a fetch if stale.
    fn switch_to(&mut self, i: usize, cx: &mut Ctx) {
        self.settings.current = i.min(self.settings.places.len().saturating_sub(1));
        self.save_settings();
        if let Some(p) = self.settings.current_place().cloned() {
            self.ensure_loaded(&p);
        }
        self.start_pending = true;
        self.forced = false;
        self.blocked = None;
        self.notice = None;
        self.maintain(cx);
    }

    fn step_place(&mut self, dir: i64, cx: &mut Ctx) -> bool {
        let n = self.settings.places.len() as i64;
        if n < 2 {
            return false;
        }
        let i = (self.settings.current as i64 + dir).rem_euclid(n) as usize;
        self.switch_to(i, cx);
        true
    }

    // ---------------------------------------------------------- network policy

    fn check_net(&mut self, cx: &mut Ctx) -> Net {
        let now = self.now();
        let Some(w) = cx.platform_mut().wifi.as_mut() else {
            return Net::Usable;
        };
        if !w.enabled() {
            return Net::Off;
        }
        let Ok(s) = w.status() else {
            return Net::Usable;
        };
        match s.state {
            WifiState::Connected => {
                self.wifi_wait_until = 0;
                Net::Usable
            }
            WifiState::Off => Net::Off,
            WifiState::Connecting | WifiState::GettingAddress => Net::Waiting,
            _ if now < self.wifi_wait_until => Net::Waiting,
            _ => Net::Down,
        }
    }

    fn due(&self, key: &str, now: i64) -> bool {
        if self.forced {
            return true;
        }
        if self
            .last_try
            .get(key)
            .is_some_and(|t| now.saturating_sub(*t) < RETRY_SECS)
        {
            return false;
        }
        match self.forecasts.get(key).and_then(|f| f.as_ref()) {
            None => true,
            Some(f) => {
                let age = cache::age_secs(f, now);
                if self.start_pending {
                    let every = self.settings.refresh.secs();
                    age >= if every > 0 {
                        STALE_SECS.min(every)
                    } else {
                        STALE_SECS
                    }
                } else {
                    let every = self.settings.refresh.secs();
                    every > 0 && age >= every
                }
            }
        }
    }

    /// Apply the fetch policy to the current place. Returns whether anything visible changed.
    fn maintain(&mut self, cx: &mut Ctx) -> bool {
        let Some(place) = self.settings.current_place().cloned() else {
            return false;
        };
        let key = key_of(&place);
        self.ensure_loaded(&place);
        if self.in_flight.contains(&key) {
            return false;
        }
        let now = self.now();
        if !self.due(&key, now) {
            self.start_pending = false;
            return self.blocked.take().is_some();
        }
        if !clock_is_set(now) {
            let e = FetchError::Net(NetError::ClockNotSet);
            let changed = self.errors.get(&key) != Some(&e) || self.blocked.is_some();
            self.errors.insert(key.clone(), e);
            self.last_try.insert(key, now);
            self.start_pending = false;
            self.forced = false;
            self.blocked = None;
            return changed;
        }
        match self.check_net(cx) {
            Net::Usable => {
                self.worker.request(Job::Forecast(place));
                self.in_flight.insert(key.clone());
                self.last_try.insert(key, now);
                self.start_pending = false;
                self.forced = false;
                self.blocked = None;
                true
            }
            other => {
                let changed = self.blocked != Some(other);
                self.blocked = Some(other);
                changed
            }
        }
    }

    /// Take finished jobs from the worker. Returns whether anything visible changed.
    fn poll(&mut self) -> bool {
        let mut changed = false;
        for done in self.worker.poll() {
            changed = true;
            match done {
                Done::Forecast(place, res) => {
                    let key = key_of(&place);
                    self.in_flight.remove(&key);
                    if !self.settings.places.iter().any(|p| key_of(p) == key) {
                        continue; // removed while it was loading
                    }
                    match res {
                        Ok(f) => {
                            let _ = cache::save(&self.cache_dir, &f);
                            self.errors.remove(&key);
                            self.forecasts.insert(key, Some(f));
                        }
                        Err(e) => {
                            self.errors.insert(key, e);
                        }
                    }
                }
                Done::Search(q, res) => {
                    if matches!(&self.search.phase, Phase::Searching(sq) if *sq == q) {
                        self.page = 0;
                        self.search.phase = match res {
                            Ok(v) => Phase::Results(q, v),
                            Err(e) => Phase::Failed(q, e),
                        };
                    }
                }
            }
        }
        changed
    }

    fn begin_search(&mut self, cx: &mut Ctx) {
        let q = self.search.query.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.page = 0;
        if !clock_is_set(self.now()) {
            self.search.phase = Phase::Failed(q, FetchError::Net(NetError::ClockNotSet));
            return;
        }
        match self.check_net(cx) {
            Net::Usable => {
                self.worker.request(Job::Search(q.clone()));
                self.search.phase = Phase::Searching(q);
            }
            other => self.search.phase = Phase::WaitNet(q, other),
        }
    }

    /// Everything a tick does. Returns whether something visible changed.
    fn on_tick(&mut self, cx: &mut Ctx) -> bool {
        let mut changed = false;
        if !self.started {
            self.started = true;
            if self.demo.wifi_off {
                if let Some(w) = cx.platform_mut().wifi.as_mut() {
                    let _ = w.set_enabled(false);
                }
            }
            if self.demo.search.take().is_some() {
                self.begin_search(cx);
            }
            changed = true;
        }
        if self.notice.take().is_some() {
            changed = true;
        }
        changed |= self.poll();
        if let Phase::WaitNet(..) = self.search.phase {
            let before = format!("{:?}", self.search.phase);
            self.begin_search(cx);
            changed |= before != format!("{:?}", self.search.phase);
        }
        changed |= self.maintain(cx);
        if self.sim {
            // The sim's clock is virtual but the worker thread is real: let it finish.
            for _ in 0..1000 {
                changed |= self.poll();
                if !self.worker.busy() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        // Ages and the chart's first hour move with time.
        let sig = format!("{}|{}", self.status_line().0, self.place_hour());
        if sig != self.sig {
            self.sig = sig;
            changed = true;
        }
        changed
    }

    fn place_hour(&self) -> u8 {
        self.forecast().map_or(0, |f| {
            crate::time::place_now(self.now(), f.utc_offset_s).hour
        })
    }

    // ---------------------------------------------------------- status

    /// The one-line status of the forecast screen, and whether a "Turn on Wi-Fi" button goes
    /// with it.
    fn status_line(&self) -> (String, bool) {
        let Some(place) = self.settings.current_place() else {
            return (String::new(), false);
        };
        let key = key_of(place);
        let now = self.now();
        let fc = self.forecasts.get(&key).and_then(|f| f.as_ref());
        let from = fc.map(|f| {
            format!(
                "Showing the forecast from {}.",
                fmt_age(cache::age_secs(f, now))
            )
        });
        if let Some(n) = &self.notice {
            return (n.clone(), false);
        }
        if self.in_flight.contains(&key) {
            return ("Updating\u{2026}".into(), false);
        }
        let Some(from) = from else {
            return (String::new(), false);
        };
        match self.blocked {
            Some(Net::Off) => return (format!("Wi-Fi is off. {from}"), true),
            Some(Net::Waiting) => return ("Waiting for Wi-Fi\u{2026}".into(), false),
            Some(Net::Down) => return (format!("Not connected to Wi-Fi. {from}"), false),
            _ => {}
        }
        if let Some(e) = self.errors.get(&key) {
            return (format!("{} {from}", e.message()), false);
        }
        let age = fc.map_or_else(String::new, |f| fmt_age(cache::age_secs(f, now)));
        (format!("Updated {age}"), false)
    }

    fn system_h24(cx: &Ctx) -> bool {
        cx.hour24()
    }

    fn page_count(&self) -> usize {
        self.sink.get().map_or(1, |i| i.pages)
    }

    fn goto(&mut self, s: Screen) -> Flow {
        self.screen = s;
        self.page = 0;
        self.sink.set(None);
        Flow::Redraw(Change::Screen)
    }

    fn turn_on_wifi(&mut self, cx: &mut Ctx) {
        let now = self.now();
        if let Some(w) = cx.platform_mut().wifi.as_mut() {
            let _ = w.set_enabled(true);
        }
        self.wifi_wait_until = now + WIFI_WAIT_SECS;
        self.forced = true;
        self.blocked = Some(Net::Waiting);
        self.maintain(cx);
        if matches!(self.search.phase, Phase::WaitNet(..)) {
            self.begin_search(cx);
        }
    }

    fn pick_result(&mut self, i: usize, cx: &mut Ctx) -> Flow {
        let Phase::Results(_, found) = &self.search.phase else {
            return Flow::Stay;
        };
        let Some(p) = found.get(i).cloned() else {
            return Flow::Stay;
        };
        let Some(idx) = self.settings.add_place(p) else {
            return Flow::Stay;
        };
        self.search.phase = Phase::Idle;
        self.search.query.clear();
        self.search.cursor = 0;
        self.search.kb_open = true;
        self.screen = Screen::Forecast;
        self.tab = Tab::Now;
        self.page = 0;
        self.switch_to(idx, cx);
        self.forced = true; // a new place has no forecast yet: fetch it now
        self.maintain(cx);
        Flow::Redraw(Change::Screen)
    }

    fn remove_place(&mut self, i: usize, cx: &mut Ctx) {
        let Some(p) = self.settings.places.get(i).cloned() else {
            return;
        };
        self.settings.remove_place(i);
        let key = key_of(&p);
        cache::remove(&self.cache_dir, &p);
        self.forecasts.remove(&key);
        self.errors.remove(&key);
        self.last_try.remove(&key);
        self.save_settings();
        if let Some(c) = self.settings.current_place().cloned() {
            self.ensure_loaded(&c);
        }
        self.start_pending = true;
        self.blocked = None;
        let _ = cx;
    }
}

impl RosieApp for WeatherApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        match self.screen {
            Screen::Forecast => self.forecast_view(cx),
            Screen::Places => self.places_view(cx),
            Screen::Confirm(i) => self.confirm_view(cx, i),
            Screen::Search => self.search_view(cx),
            Screen::Settings => self.settings_view(cx),
        }
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        self.notice = None;
        let content = Flow::Redraw(Change::Content);
        match msg {
            Msg::Close => Flow::Exit(0),
            Msg::Redraw => Flow::Redraw(Change::Screen),
            Msg::Back => match self.screen {
                Screen::Forecast => Flow::Exit(0),
                Screen::Confirm(_) => self.goto(Screen::Places),
                Screen::Search if self.search.from_places => self.goto(Screen::Places),
                _ => self.goto(Screen::Forecast),
            },
            Msg::Tab(i) => {
                self.tab = if i == 0 { Tab::Now } else { Tab::Days };
                Flow::Redraw(Change::Screen)
            }
            Msg::PrevPlace => {
                if self.step_place(-1, cx) {
                    content
                } else {
                    Flow::Stay
                }
            }
            Msg::NextPlace => {
                if self.step_place(1, cx) {
                    content
                } else {
                    Flow::Stay
                }
            }
            Msg::OpenPlaces => {
                let places = self.settings.places.clone();
                for p in &places {
                    self.ensure_loaded(p);
                }
                self.goto(Screen::Places)
            }
            Msg::OpenSettings => self.goto(Screen::Settings),
            Msg::Refresh => {
                let Some(key) = self.current_key() else {
                    return Flow::Stay;
                };
                let now = self.now();
                let recent = self
                    .last_try
                    .get(&key)
                    .is_some_and(|t| now.saturating_sub(*t) < MANUAL_GAP_SECS);
                let has = self.forecasts.get(&key).is_some_and(|f| f.is_some());
                if recent
                    && has
                    && !self.errors.contains_key(&key)
                    && !self.in_flight.contains(&key)
                {
                    self.notice = Some("Up to date".into());
                    return content;
                }
                self.forced = true;
                self.maintain(cx);
                content
            }
            Msg::WifiOn => {
                self.turn_on_wifi(cx);
                content
            }
            Msg::Changed => content,
            Msg::PagePrev => {
                self.page = self.page.saturating_sub(1);
                content
            }
            Msg::PageNext => {
                self.page = (self.page + 1).min(self.page_count().saturating_sub(1));
                content
            }
            Msg::SelectPlace(i) => {
                self.switch_to(i, cx);
                self.screen = Screen::Forecast;
                self.page = 0;
                Flow::Redraw(Change::Screen)
            }
            Msg::MoveUp(i) => {
                if i > 0 {
                    self.settings.move_place(i, i - 1);
                    self.save_settings();
                }
                content
            }
            Msg::AskRemove(i) => self.goto(Screen::Confirm(i)),
            Msg::ConfirmRemove(i) => {
                self.remove_place(i, cx);
                self.goto(Screen::Places)
            }
            Msg::AddPlace => {
                self.search = Search::new();
                self.search.from_places = self.screen == Screen::Places;
                self.goto(Screen::Search)
            }
            Msg::FocusField(i) => {
                self.search.kb_open = true;
                self.search.cursor = i.min(self.search.query.chars().count());
                Flow::Redraw(Change::Screen)
            }
            Msg::Key(k) => {
                let (mut kb, mut cur) = (self.search.kb, self.search.cursor);
                let out = kb.apply_at(k, &mut self.search.query, &mut cur);
                self.search.kb = kb;
                self.search.cursor = cur;
                match out {
                    Some(KeyPress::Enter) => {
                        self.search.kb_open = false;
                        self.begin_search(cx);
                        return Flow::Redraw(Change::Screen);
                    }
                    Some(KeyPress::Hide) => {
                        self.search.kb_open = false;
                        return Flow::Redraw(Change::Screen);
                    }
                    _ => {}
                }
                content
            }
            Msg::RunSearch => {
                self.search.kb_open = false;
                self.begin_search(cx);
                content
            }
            Msg::PickResult(i) => self.pick_result(i, cx),
            Msg::CycleTemp => {
                self.settings.temp = self.settings.temp.next();
                self.save_settings();
                content
            }
            Msg::CycleWind => {
                self.settings.wind = self.settings.wind.next();
                self.save_settings();
                content
            }
            Msg::CyclePrecip => {
                self.settings.precip = self.settings.precip.next();
                self.save_settings();
                content
            }
            Msg::CycleClock => {
                self.settings.clock = self.settings.clock.next();
                self.save_settings();
                content
            }
            Msg::CycleRefresh => {
                self.settings.refresh = self.settings.refresh.next();
                self.save_settings();
                content
            }
        }
    }

    /// A USB keyboard types the place name while the field is open; otherwise the default
    /// (page keys, Esc = Back).
    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        if matches!(self.screen, Screen::Search) && self.search.kb_open && key.down {
            if let Some(k) = key.key_press() {
                return Some(Msg::Key(k));
            }
        }
        if !key.down {
            return None;
        }
        rosie_app::rosie_platform::nav_key(key.code, key.mods).and_then(|k| self.key(k, cx))
    }

    fn devices_changed(&mut self, _keyboards: u8, _pointers: u8, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Redraw)
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        match (key, self.screen) {
            (Key::Back, _) => Some(Msg::Back),
            (Key::PageForward, Screen::Forecast) => Some(Msg::NextPlace),
            (Key::PageBack, Screen::Forecast) => Some(Msg::PrevPlace),
            (Key::PageForward, Screen::Places | Screen::Search) => Some(Msg::PageNext),
            (Key::PageBack, Screen::Places | Screen::Search) => Some(Msg::PagePrev),
            _ => None,
        }
    }

    fn swipe(&mut self, dir: Dir, _cx: &mut Ctx) -> Option<Msg> {
        if self.screen != Screen::Forecast {
            return None;
        }
        match dir {
            Dir::Left => Some(Msg::NextPlace),
            Dir::Right => Some(Msg::PrevPlace),
            _ => None,
        }
    }

    fn tick(&mut self, cx: &mut Ctx) -> Option<Msg> {
        self.on_tick(cx).then_some(Msg::Changed)
    }

    fn tick_every(&self) -> Option<Duration> {
        let waiting = matches!(self.blocked, Some(Net::Waiting))
            || matches!(self.search.phase, Phase::WaitNet(..))
            || self.forced;
        let fast = !self.started
            || self.worker.busy()
            || waiting
            || self.in_flight.len() + usize::from(self.demo.search.is_some()) > 0;
        // The SDK schedules the next tick with the interval read before the previous one, so a
        // long idle interval would delay the result of a fetch the user just asked for.
        Some(Duration::from_millis(if fast { FAST_MS } else { IDLE_MS }))
    }
}
