//! Drives the Feeds UI headless on the sim platform with the fixture sites and a fixed clock.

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
use rosie_feeds::net::NetError;
use rosie_feeds::store::{self, Settings, Subs, TextSize};
use rosie_feeds::ui::demo::{fixture_dir, seed_feed, FixtureTransport, DEMO_NOW, FEEDS};
use rosie_feeds::ui::{FeedsApp, Msg, Phase, Scope, Screen};
use rosie_feeds::worker::Worker;

const NOW: i64 = DEMO_NOW;
const FRESH: i64 = NOW - 600;

// Where things are on the 825 x 1200 screen.
const BTN_Y: i32 = 151; // the row of three buttons under the title
const LEFT: i32 = 160;
const MID: i32 = 412;
const RIGHT: i32 = 663;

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

/// Let virtual time pass (the tick fires) with a tap in a dead spot (the status bar).
fn pause(t: &mut u64) -> Vec<Vec<Event>> {
    *t += 1500;
    tap(1, 1, t)
}

fn env_for(root: &Path) -> AppEnv {
    let r = root.to_string_lossy().to_string();
    let d = root.join("data").to_string_lossy().to_string();
    let b = root.join("books").to_string_lossy().to_string();
    AppEnv::from_lookup(move |k| match k {
        "ROSIE_SIM_ROOT" => Some(r.clone()),
        "ROSIE_APP_DATA" => Some(d.clone()),
        "ROSIE_BOOKS" => Some(b.clone()),
        "ROSIE_PLATFORM" => Some("sim".into()),
        _ => None,
    })
}

/// The app wrapped so a test can look at its state after `run_with` consumed it.
struct Spy {
    app: FeedsApp,
    seen: Rc<RefCell<Seen>>,
}

#[derive(Default)]
struct Seen {
    status: String,
    notice: Option<String>,
    screen: Option<Screen>,
    rows: Vec<(String, bool)>,
    /// Title key of the open article, its page and page count.
    open: Option<(String, usize, usize, bool)>,
    phase: String,
    /// Every (article, page) shown, in order, without repeats.
    trail: Vec<(String, usize)>,
}

impl RosieApp for Spy {
    type Msg = Msg;
    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        let el = self.app.view(cx);
        let mut s = self.seen.borrow_mut();
        s.status = self.app.status_text();
        s.notice = self.app.notice().map(str::to_string);
        s.screen = Some(self.app.screen());
        s.rows = self
            .app
            .rows()
            .into_iter()
            .map(|r| (r.title, r.read))
            .collect();
        let (page, pages) = self.app.article_pages();
        s.open = self
            .app
            .open()
            .map(|o| (o.key.clone(), page, pages, o.full));
        s.phase = match self.app.phase() {
            Phase::Idle => "idle".into(),
            Phase::Searching(_) => "searching".into(),
            Phase::Results(_, f) => format!("results {}", f.len()),
            Phase::Listed(_, f) => format!("listed {}", f.len()),
            Phase::Failed(_, e) => format!("failed {e:?}"),
            Phase::WaitNet(_, n) => format!("wait {n:?}"),
        };
        drop(s);
        el
    }
    fn update(&mut self, m: Msg, cx: &mut Ctx) -> Flow {
        let f = self.app.update(m, cx);
        // The page count is known after layout, so the trail is taken from what was last drawn.
        if let Some(o) = self.app.open() {
            let at = (o.key.clone(), o.page);
            let mut s = self.seen.borrow_mut();
            if s.trail.last() != Some(&at) {
                s.trail.push(at);
            }
        }
        f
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
        // After a layout: the page count of the open article is known now.
        let (page, pages) = self.app.article_pages();
        self.seen.borrow_mut().open = self
            .app
            .open()
            .map(|o| (o.key.clone(), page, pages, o.full));
        self.app.tick(cx)
    }
    fn tick_every(&self) -> Option<Duration> {
        self.app.tick_every()
    }
}

struct Run {
    calls: Arc<Mutex<Vec<String>>>,
    seen: Rc<RefCell<Seen>>,
    #[allow(dead_code)]
    h: SimHandle,
}

impl Run {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn screen(&self) -> Screen {
        self.seen.borrow().screen.unwrap()
    }
}

/// Puts the app on a screen before it runs.
type Prepare = Box<dyn FnOnce(&mut FeedsApp)>;

#[derive(Default)]
struct Setup {
    fail: Option<NetError>,
    clock_unset: bool,
    wifi_off: bool,
    search: Option<&'static str>,
    prepare: Option<Prepare>,
}

fn run(root: &Path, setup: Setup, script: Vec<Vec<Event>>) -> Run {
    let env = env_for(root);
    std::fs::create_dir_all(root.join("data")).unwrap();
    let mut t = FixtureTransport::new(fixture_dir());
    if let Some(e) = setup.fail {
        t = t.failing(e);
    }
    let calls = t.calls();
    let now = if setup.clock_unset { 0 } else { NOW };
    let clock: Arc<dyn Fn() -> i64 + Send + Sync> = Arc::new(move || now);
    let mut app = FeedsApp::new(&env, Worker::new(Arc::new(t), clock.clone()), clock);
    if let Some(q) = setup.search {
        app.demo_search(q);
    }
    if let Some(f) = setup.prepare {
        f(&mut app);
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

fn data(root: &Path) -> std::path::PathBuf {
    root.join("data")
}

fn seed_all(root: &Path, fetched: i64) {
    std::fs::create_dir_all(data(root)).unwrap();
    for i in 0..FEEDS.len() {
        seed_feed(&data(root), i, fetched, 0);
    }
}

fn unread_titles(root: &Path, id: u32) -> Vec<String> {
    store::load_feed(&data(root), id)
        .entries
        .iter()
        .filter(|e| !e.read)
        .map(|e| e.title.clone())
        .collect()
}

#[test]
fn fresh_feeds_show_without_a_request() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), FRESH);
    let mut t = 1000;
    let r = run(root.path(), Setup::default(), pause(&mut t));
    assert!(r.calls().is_empty(), "{:?}", r.calls());
    assert_eq!(r.seen.borrow().status, "Updated 10 min ago.");
    assert_eq!(r.screen(), Screen::Home);
}

#[test]
fn stale_feeds_are_refreshed_once_with_their_etags() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), NOW - 2 * 3600);
    let mut t = 1000;
    let mut s = vec![];
    for _ in 0..4 {
        s.extend(pause(&mut t));
    }
    let r = run(root.path(), Setup::default(), s);
    let mut calls = r.calls();
    calls.sort();
    let mut want: Vec<String> = FEEDS.iter().map(|f| f.1.to_string()).collect();
    want.sort();
    assert_eq!(calls, want);
    let subs = Subs::load(&data(root.path()));
    assert!(
        subs.feeds
            .iter()
            .all(|f| f.last_ok == NOW && f.error.is_none()),
        "{subs:?}"
    );
    // Nothing changed on the sites (they answered "not modified"), so nothing is new.
    assert_eq!(subs.unread(), 17);
    assert_eq!(r.seen.borrow().notice.as_deref(), Some("No new articles."));
}

#[test]
fn refresh_can_be_turned_off_and_asked_for_by_hand() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), NOW - 2 * 3600);
    Settings {
        refresh_on_open: false,
        ..Settings::default()
    }
    .save(&data(root.path()))
    .unwrap();
    let mut t = 1000;
    let r = run(root.path(), Setup::default(), pause(&mut t));
    assert!(r.calls().is_empty());
    assert_eq!(r.seen.borrow().status, "Updated 2 h ago.");

    let mut s = pause(&mut t);
    s.extend(tap(MID, BTN_Y, &mut t)); // Refresh
    s.extend(pause(&mut t));
    s.extend(pause(&mut t));
    let r = run(root.path(), Setup::default(), s);
    assert_eq!(r.calls().len(), 4);
}

#[test]
fn imported_feeds_get_their_articles_on_the_first_refresh() {
    let root = tempfile::tempdir().unwrap();
    let opml = format!(
        "<opml version=\"2.0\"><body><outline text=\"Blogs\"><outline type=\"rss\" text=\"Lantern\" xmlUrl=\"{}\"/><outline type=\"rss\" xmlUrl=\"{}\"/></outline></body></opml>",
        FEEDS[0].1, FEEDS[2].1
    );
    let env = env_for(root.path());
    std::fs::create_dir_all(&env.books).unwrap();
    std::fs::write(env.books.join("subscriptions.opml"), opml).unwrap();
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(MID, 733, &mut t)); // "Settings and import" on the empty screen
    s.extend(tap(MID, 493, &mut t)); // Import feeds
    for _ in 0..3 {
        s.extend(pause(&mut t));
    }
    let r = run(root.path(), Setup::default(), s);
    let subs = Subs::load(&data(root.path()));
    assert_eq!(
        subs.feeds.len(),
        2,
        "{:?} {:?}",
        r.screen(),
        r.seen.borrow().notice
    );
    assert_eq!(subs.feeds[0].title, "Lantern");
    assert_eq!((subs.feeds[0].total, subs.feeds[0].unread), (7, 7));
    // The second had no name in the file: it takes the feed's own.
    assert_eq!(subs.feeds[1].title, "Tidewater Workshop");
    assert_eq!(subs.feeds[1].total, 4);
    assert!(subs.feeds.iter().all(|f| f.last_ok == NOW));
}

#[test]
fn reading_marks_articles_read_and_pages_run_into_the_next_article() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), FRESH);
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(300, 375, &mut t)); // The Paper Lantern
    s.extend(tap(400, 330, &mut t)); // its newest article
    s.extend(key(Key::PageForward, &mut t)); // page 2
    s.extend(key(Key::PageForward, &mut t)); // the next article
    s.extend(key(Key::PageBack, &mut t)); // back to the first one, at its last page
    s.extend(tap(700, 700, &mut t)); // tap the right side: forward again
    s.extend(key(Key::Back, &mut t));
    let r = run(root.path(), Setup::default(), s);
    assert_eq!(r.screen(), Screen::Entries);
    let seen = r.seen.borrow();
    let trail: Vec<(&str, usize)> = seen.trail.iter().map(|(k, p)| (k.as_str(), *p)).collect();
    assert_eq!(trail.len(), 5, "{trail:?}");
    let (first, second) = (trail[0].0, trail[2].0);
    assert_ne!(first, second);
    assert_eq!((trail[0].1, trail[1]), (0, (first, 1)));
    assert_eq!(trail[2], (second, 0));
    assert_eq!(trail[3].0, first);
    assert!(
        trail[3].1 >= 1,
        "the previous article opens at its end: {trail:?}"
    );
    assert_eq!(trail[4], (second, 0));
    drop(seen);
    assert_eq!(unread_titles(root.path(), 1).len(), 5);
    let subs = Subs::load(&data(root.path()));
    assert_eq!(subs.get(1).unwrap().unread, 5);
    assert!(r.calls().is_empty());
}

#[test]
fn keep_unread_and_hold_to_toggle() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), FRESH);
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(300, 375, &mut t)); // The Paper Lantern
    s.extend(tap(400, 330, &mut t)); // open the newest
    s.extend(tap(RIGHT, BTN_Y, &mut t)); // Keep unread: back in the list, still unread
    let r = run(root.path(), Setup::default(), s);
    assert_eq!(r.screen(), Screen::Entries);
    assert_eq!(unread_titles(root.path(), 1).len(), 7);

    // A long press on the second article marks it read without opening it.
    let mut s = pause(&mut t);
    s.extend(tap(300, 375, &mut t));
    t += 400;
    s.push(vec![Event::Touch {
        id: 0,
        phase: TouchPhase::Down,
        x: 400,
        y: 446,
        time_ms: t,
    }]);
    s.push(vec![Event::Touch {
        id: 0,
        phase: TouchPhase::Up,
        x: 400,
        y: 446,
        time_ms: t + 900,
    }]);
    t += 900;
    s.extend(pause(&mut t));
    let r = run(root.path(), Setup::default(), s);
    assert_eq!(r.screen(), Screen::Entries);
    let unread = unread_titles(root.path(), 1);
    assert_eq!(unread.len(), 6, "{unread:?}");
    assert!(!unread.contains(&"The case for page turns".to_string()));
}

#[test]
fn mark_all_read_and_the_unread_filter() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), FRESH);
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(300, 279, &mut t)); // All articles
    s.extend(tap(250, 215, &mut t)); // Mark all read
    let r = run(root.path(), Setup::default(), s);
    assert_eq!(Subs::load(&data(root.path())).unread(), 0);
    // The list is a snapshot: the articles stay where they were, now read.
    assert_eq!(r.seen.borrow().rows.len(), 17);
    assert!(r.seen.borrow().rows.iter().all(|r| r.1));

    // Next time the unread list is empty; "All" brings them back, and that choice is kept.
    let mut s = pause(&mut t);
    s.extend(tap(300, 279, &mut t));
    let r = run(root.path(), Setup::default(), s);
    assert!(r.seen.borrow().rows.is_empty());
    let mut s = pause(&mut t);
    s.extend(tap(300, 279, &mut t));
    s.extend(tap(620, 147, &mut t)); // All
    let r = run(root.path(), Setup::default(), s);
    assert_eq!(r.seen.borrow().rows.len(), 17);
    assert!(!Settings::load(&data(root.path())).unread_only);
    // Newest first across feeds.
    assert_eq!(r.seen.borrow().rows[0].0, "A screen that waits");
}

#[test]
fn finding_a_site_and_tapping_a_feed_subscribes_without_fetching_it_twice() {
    let root = tempfile::tempdir().unwrap();
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(pause(&mut t));
    s.extend(tap(300, 280, &mut t)); // the first feed found
    s.extend(tap(300, 375, &mut t)); // the second
    s.extend(tap(300, 375, &mut t)); // again: already added, nothing happens
    let r = run(
        root.path(),
        Setup {
            search: Some("lantern.example"),
            ..Setup::default()
        },
        s,
    );
    assert_eq!(r.seen.borrow().phase, "results 2");
    let subs = Subs::load(&data(root.path()));
    let titles: Vec<&str> = subs.feeds.iter().map(|f| f.title.as_str()).collect();
    assert_eq!(
        titles,
        ["The Paper Lantern", "The Paper Lantern: short notes"]
    );
    assert_eq!((subs.feeds[0].total, subs.feeds[0].unread), (7, 7));
    assert_eq!(subs.feeds[0].last_ok, NOW);
    assert_eq!(subs.feeds[0].site_url, "https://lantern.example/");
    assert_eq!(store::load_feed(&data(root.path()), 2).entries.len(), 4);
    assert!(!store::load_contents(&data(root.path()), 1).is_empty());
    assert_eq!(r.calls().len(), 3, "{:?}", r.calls());
}

#[test]
fn typing_an_address_on_a_usb_keyboard_searches() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), FRESH);
    let mut t = 1000;
    let mut s = vec![vec![Event::Devices {
        keyboards: 1,
        pointers: 0,
        time_ms: t,
    }]];
    s.extend(pause(&mut t));
    s.extend(tap(LEFT, BTN_Y, &mut t)); // Add feed
    let mods = Default::default();
    let keys = [
        (49, 'n'),
        (24, 'o'),
        (33, 'f'),
        (18, 'e'),
        (18, 'e'),
        (32, 'd'),
        (31, 's'),
        (52, '.'),
        (18, 'e'),
        (45, 'x'),
        (30, 'a'),
        (50, 'm'),
        (25, 'p'),
        (38, 'l'),
        (18, 'e'),
    ];
    for (code, ch) in keys
        .iter()
        .map(|(c, ch)| (*c, Some(*ch)))
        .chain([(28, None)])
    {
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
    s.extend(pause(&mut t));
    let r = run(root.path(), Setup::default(), s);
    assert_eq!(r.screen(), Screen::Add);
    assert_eq!(r.seen.borrow().phase, "results 0");
    assert_eq!(r.calls()[0], "https://nofeeds.example/");
}

#[test]
fn searching_with_wifi_off_waits_and_asks() {
    let root = tempfile::tempdir().unwrap();
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(pause(&mut t));
    let r = run(
        root.path(),
        Setup {
            search: Some("lantern.example"),
            wifi_off: true,
            ..Setup::default()
        },
        s,
    );
    assert_eq!(r.seen.borrow().phase, "wait Off");
    assert!(r.calls().is_empty());
}

#[test]
fn wifi_off_shows_saved_articles_and_the_button_turns_it_on() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), NOW - 5 * 3600);
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(pause(&mut t));
    let r = run(
        root.path(),
        Setup {
            wifi_off: true,
            ..Setup::default()
        },
        s,
    );
    assert_eq!(
        r.seen.borrow().status,
        "Wi-Fi is off. Showing saved articles."
    );
    assert!(r.calls().is_empty());

    let mut s = pause(&mut t);
    s.extend(pause(&mut t));
    s.extend(tap(MID, 245, &mut t)); // Turn on Wi-Fi
    for _ in 0..6 {
        s.extend(pause(&mut t));
    }
    let r = run(
        root.path(),
        Setup {
            wifi_off: true,
            ..Setup::default()
        },
        s,
    );
    assert!(r.h.borrow().wifi.enabled);
    assert_eq!(r.calls().len(), 4, "{}", r.seen.borrow().status);
}

#[test]
fn an_unset_clock_is_explained_and_nothing_is_fetched() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), NOW - 5 * 3600);
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(MID, BTN_Y, &mut t)); // Refresh
    s.extend(pause(&mut t));
    let r = run(
        root.path(),
        Setup {
            clock_unset: true,
            ..Setup::default()
        },
        s,
    );
    assert!(
        r.seen
            .borrow()
            .status
            .starts_with("The device clock is not set"),
        "{}",
        r.seen.borrow().status
    );
    assert!(r.calls().is_empty());
}

#[test]
fn a_failing_site_keeps_the_saved_articles_and_says_why() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), NOW - 2 * 3600);
    let mut t = 1000;
    let mut s = pause(&mut t);
    for _ in 0..3 {
        s.extend(pause(&mut t));
    }
    let r = run(
        root.path(),
        Setup {
            fail: Some(NetError::Http(503)),
            ..Setup::default()
        },
        s,
    );
    assert_eq!(
        r.seen.borrow().notice.as_deref(),
        Some("No new articles. 4 of 4 feeds could not be updated.")
    );
    let subs = Subs::load(&data(root.path()));
    assert!(subs
        .feeds
        .iter()
        .all(|f| f.error.is_some() && f.last_ok == NOW - 2 * 3600 && f.total > 0));
    assert_eq!(store::load_feed(&data(root.path()), 1).entries.len(), 7);
}

#[test]
fn full_text_replaces_the_summary_and_is_kept() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), FRESH);
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(LEFT, BTN_Y, &mut t)); // Full text
    s.extend(pause(&mut t));
    s.extend(pause(&mut t));
    let prepare: Prepare = Box::new(|a| a.demo_article(Scope::Feed(1), 1, 0));
    let r = run(
        root.path(),
        Setup {
            prepare: Some(prepare),
            ..Setup::default()
        },
        s,
    );
    assert_eq!(
        r.calls(),
        ["https://lantern.example/2026/12/the-case-for-page-turns"]
    );
    let seen = r.seen.borrow();
    let (key, _, pages, full) = seen.open.clone().unwrap();
    assert!(full);
    assert!(pages >= 2, "{pages}");
    drop(seen);
    let body = &store::load_contents(&data(root.path()), 1)[&key];
    assert!(body.contains("Pages are a promise"));
    let f = store::load_feed(&data(root.path()), 1);
    assert!(f.entries.iter().find(|e| e.key == key).unwrap().full);
}

#[test]
fn open_in_reader_writes_a_book_and_leaves() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), FRESH);
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(MID, BTN_Y, &mut t)); // In reader
    s.extend(pause(&mut t));
    let prepare: Prepare = Box::new(|a| a.demo_article(Scope::Feed(1), 0, 0));
    let r = run(
        root.path(),
        Setup {
            prepare: Some(prepare),
            ..Setup::default()
        },
        s,
    );
    let env = env_for(root.path());
    let path = env
        .books
        .join("Feeds/The Paper Lantern/A screen that waits.html");
    let doc = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} ({:?})", path.display(), r.seen.borrow().open));
    assert!(doc.contains("<h1>A screen that waits</h1>"));
    assert!(doc.contains("<h2>What stillness buys</h2>"));
    assert!(doc.contains("lantern.example/2026/12/a-screen-that-waits"));
    // Reading it there counts as read here.
    assert_eq!(unread_titles(root.path(), 1).len(), 6);
}

#[test]
fn removing_a_feed_deletes_its_articles() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), FRESH);
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(MID, 734, &mut t)); // Remove feed
    s.extend(tap(MID, 356, &mut t)); // Remove
    let prepare: Prepare = Box::new(|a| a.demo_screen(Screen::FeedInfo(1)));
    let r = run(
        root.path(),
        Setup {
            prepare: Some(prepare),
            ..Setup::default()
        },
        s,
    );
    assert_eq!(r.screen(), Screen::Home);
    let subs = Subs::load(&data(root.path()));
    assert_eq!(subs.feeds.len(), 3);
    assert!(subs.get(1).is_none());
    assert!(store::load_feed(&data(root.path()), 1).entries.is_empty());
    assert!(!data(root.path()).join("feeds/1.json").exists());
    // Ids are not reused.
    assert_eq!(subs.next_id, 5);
}

#[test]
fn settings_cycle_persist_and_export() {
    let root = tempfile::tempdir().unwrap();
    seed_all(root.path(), FRESH);
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(RIGHT, BTN_Y, &mut t)); // Settings
    s.extend(tap(MID, 337, &mut t)); // Text size: Medium -> Large
    s.extend(tap(MID, 409, &mut t)); // Article font: Serif -> Sans
    s.extend(tap(MID, 588, &mut t)); // Export feeds
    let r = run(root.path(), Setup::default(), s);
    let st = Settings::load(&data(root.path()));
    assert_eq!(st.text_size, TextSize::Large);
    assert!(!st.serif);
    let env = env_for(root.path());
    let out = std::fs::read_to_string(env.books.join("feeds.opml"))
        .unwrap_or_else(|e| panic!("{e}: {:?}", r.seen.borrow().notice));
    let back = rosie_feeds::opml::parse(&out);
    assert_eq!(back.len(), 4);
    assert_eq!(back[0].url, FEEDS[0].1);
    assert!(r
        .seen
        .borrow()
        .notice
        .as_deref()
        .unwrap()
        .starts_with("Saved 4 feeds"));
}

#[test]
fn bigger_type_makes_more_pages() {
    let pages = |size: TextSize| {
        let root = tempfile::tempdir().unwrap();
        seed_all(root.path(), FRESH);
        Settings {
            text_size: size,
            ..Settings::default()
        }
        .save(&data(root.path()))
        .unwrap();
        let mut t = 1000;
        let prepare: Prepare = Box::new(|a| a.demo_article(Scope::Feed(1), 0, 0));
        let r = run(
            root.path(),
            Setup {
                prepare: Some(prepare),
                ..Setup::default()
            },
            pause(&mut t),
        );
        let n = r.seen.borrow().open.clone().unwrap().2;
        n
    };
    let (small, huge) = (pages(TextSize::Small), pages(TextSize::Huge));
    assert!(small >= 1 && huge > small, "{small} {huge}");
}

#[test]
fn every_demo_scene_draws() {
    for scene in [
        "home",
        "list",
        "feed",
        "article",
        "article-2",
        "fulltext",
        "add",
        "add-kb",
        "found",
        "notfound",
        "info",
        "confirm",
        "settings",
        "offline",
        "clock",
        "error",
        "empty",
    ] {
        let root = tempfile::tempdir().unwrap();
        let env = env_for(root.path());
        let app = rosie_feeds::ui::demo::scene(&env, scene);
        let (p, h) = headless_in(root.path());
        let mut t = 1000;
        h.borrow_mut().script = pause(&mut t).into();
        assert_eq!(run_with(app, p, env).unwrap(), 0, "{scene}");
        let dark = h.borrow().screen.iter().filter(|&&v| v < 100).count();
        assert!(dark > 3000, "{scene}: {dark} dark pixels");
    }
}

// ---------------------------------------------------------------- the feed directory

fn with_directory(screen: Screen) -> Option<Prepare> {
    Some(Box::new(move |a: &mut FeedsApp| {
        a.demo_directory(rosie_feeds::ui::demo::demo_directory());
        a.demo_screen(screen);
    }))
}

const ROW1_Y: i32 = 210; // list rows under a one-line head
const ROW2_Y: i32 = 305;
const ROW3_Y: i32 = 400;

#[test]
fn browsing_the_directory_adds_a_feed_with_its_articles() {
    let root = tempfile::tempdir().unwrap();
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(300, ROW1_Y, &mut t)); // the first topic
    s.extend(pause(&mut t));
    s.extend(tap(300, ROW2_Y, &mut t)); // its second feed
    s.extend(pause(&mut t));
    s.extend(tap(300, ROW2_Y, &mut t)); // again: added already, nothing happens
    s.extend(pause(&mut t));
    let r = run(
        root.path(),
        Setup {
            prepare: with_directory(Screen::Browse),
            ..Setup::default()
        },
        s,
    );
    assert_eq!(r.screen(), Screen::Topic(0));
    assert_eq!(r.calls(), ["https://lantern.example/notes/atom.xml"]);
    let subs = Subs::load(&data(root.path()));
    assert_eq!(subs.feeds.len(), 1);
    // Under the directory's name and address, with what the fetch brought.
    assert_eq!(
        (subs.feeds[0].title.as_str(), subs.feeds[0].url.as_str()),
        (
            "Lantern: short notes",
            "https://lantern.example/notes/atom.xml"
        )
    );
    assert_eq!((subs.feeds[0].total, subs.feeds[0].last_ok), (4, NOW));
    assert!(subs.feeds[0].etag.is_some());
    assert_eq!(store::load_feed(&data(root.path()), 1).entries.len(), 4);
}

#[test]
fn a_directory_feed_that_is_gone_says_so_and_adds_nothing() {
    let root = tempfile::tempdir().unwrap();
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(300, ROW3_Y, &mut t)); // "Gone Quiet": the site has no such page
    s.extend(pause(&mut t));
    let r = run(
        root.path(),
        Setup {
            prepare: with_directory(Screen::Topic(0)),
            ..Setup::default()
        },
        s,
    );
    let notice = r.seen.borrow().notice.clone().unwrap_or_default();
    assert_eq!(notice, "Gone Quiet does not answer with a feed right now.");
    assert!(Subs::load(&data(root.path())).feeds.is_empty());
}

#[test]
fn picking_a_directory_feed_with_wifi_off_asks_for_wifi() {
    let root = tempfile::tempdir().unwrap();
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(300, ROW1_Y, &mut t));
    s.extend(pause(&mut t));
    let r = run(
        root.path(),
        Setup {
            prepare: with_directory(Screen::Topic(0)),
            wifi_off: true,
            ..Setup::default()
        },
        s,
    );
    // The pause's tap clears the notice; what matters is that nothing was fetched or added.
    assert!(r.calls().is_empty());
    assert!(Subs::load(&data(root.path())).feeds.is_empty());
}

#[test]
fn words_look_in_the_directory_without_a_request() {
    let root = tempfile::tempdir().unwrap();
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(pause(&mut t));
    let prepare: Prepare =
        Box::new(|a: &mut FeedsApp| a.demo_directory(rosie_feeds::ui::demo::demo_directory()));
    let r = run(
        root.path(),
        Setup {
            search: Some("lantern notes"),
            prepare: Some(prepare),
            ..Setup::default()
        },
        s,
    );
    assert_eq!(r.seen.borrow().phase, "listed 2");
    assert!(r.calls().is_empty());

    let root = tempfile::tempdir().unwrap();
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(300, 280, &mut t)); // the first match (the head has two lines here)
    s.extend(pause(&mut t));
    s.extend(key(Key::Back, &mut t)); // back from the add screen to the feeds
    let prepare: Prepare =
        Box::new(|a: &mut FeedsApp| a.demo_directory(rosie_feeds::ui::demo::demo_directory()));
    let r = run(
        root.path(),
        Setup {
            search: Some("tidewater"),
            prepare: Some(prepare),
            ..Setup::default()
        },
        s,
    );
    assert_eq!(r.calls(), ["https://tidewater.example/feed.json"]);
    assert_eq!(
        Subs::load(&data(root.path())).feeds[0].title,
        "Tidewater Dispatch"
    );
    assert_eq!(r.screen(), Screen::Home);
}

#[test]
fn back_from_the_directory_returns_to_where_it_was_opened() {
    let root = tempfile::tempdir().unwrap();
    let mut t = 1000;
    let mut s = pause(&mut t);
    s.extend(tap(300, ROW1_Y, &mut t)); // a topic
    s.extend(key(Key::Back, &mut t)); // the topics
    s.extend(key(Key::Back, &mut t)); // the first-start screen
    let r = run(
        root.path(),
        Setup {
            prepare: with_directory(Screen::Browse),
            ..Setup::default()
        },
        s,
    );
    assert_eq!(r.screen(), Screen::Home);
}
