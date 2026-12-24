//! Demo scenes for screenshots and tests: `FEEDS_DEMO=<scene>` builds the app on a fixture
//! transport (made-up sites from `tests/fixtures`, no network) and a fixed clock.
//!
//! Scenes: home, list, feed, article, article-2, fulltext, add, add-kb, found, notfound,
//! browse, topic, words, info, confirm, settings, offline, clock, error, empty.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rosie_app::AppEnv;

use super::{FeedsApp, Scope, Screen};
use crate::directory::{self, Topic};
use crate::feed;
use crate::net::{Fetched, NetError, Request, Response, Transport};
use crate::store::{self, Contents, FeedFile, Settings, Subs};
use crate::worker::Worker;

/// The demo clock: 2026-12-11 22:43 UTC, a few hours after the newest fixture article.
pub const DEMO_NOW: i64 = 1_797_029_000;

/// The fixture directory baked in at build time.
pub fn fixture_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"))
}

/// The made-up feeds: fixture file, address, content type.
pub const FEEDS: [(&str, &str, &str); 4] = [
    (
        "lantern.rss",
        "https://lantern.example/feed.xml",
        "application/rss+xml; charset=utf-8",
    ),
    (
        "lantern-notes.atom",
        "https://lantern.example/notes/atom.xml",
        "application/atom+xml",
    ),
    (
        "tidewater.json",
        "https://tidewater.example/feed.json",
        "application/feed+json",
    ),
    (
        "almanac.rdf",
        "http://almanac.example/index.rdf",
        "text/xml",
    ),
];

/// A directory of the made-up sites, in place of the shipped one.
pub fn demo_directory() -> Vec<Topic> {
    directory::parse(
        "[Reading and paper]\n\
         The Paper Lantern | https://lantern.example/feed.xml | Notes on books and the tools for reading them\n\
         Lantern: short notes | https://lantern.example/notes/atom.xml | Links and asides\n\
         Gone Quiet | https://lantern.example/gone.xml | A feed that is no longer there\n\
         [Coast and weather]\n\
         Tidewater Dispatch | https://tidewater.example/feed.json | Tides, boats and harbour news\n\
         [Calendars]\n\
         The Almanac | http://almanac.example/index.rdf | Sky and season, week by week\n",
    )
}

/// Serves the fixture sites; records every URL it was asked for.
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

/// The entity tag every fixture feed is served with.
pub const ETAG: &str = "\"fixture-1\"";

impl Transport for FixtureTransport {
    fn get(&self, req: &Request) -> Result<Fetched, NetError> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(req.url.clone());
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        let url = req.url.as_str();
        let rest = url.split_once("://").map_or(url, |p| p.1);
        let (host, path) = rest.split_once('/').map_or((rest, ""), |p| p);
        let (file, ctype) = if let Some(f) = FEEDS.iter().find(|f| f.1 == url) {
            if req.etag.as_deref() == Some(ETAG) {
                return Ok(Fetched::NotModified);
            }
            (f.0, f.2)
        } else {
            match (host, path) {
                ("lantern.example" | "www.lantern.example", "") => {
                    ("lantern-home.html", "text/html; charset=utf-8")
                }
                ("lantern.example", p) if p.starts_with("2026/") => {
                    ("lantern-article.html", "text/html; charset=utf-8")
                }
                ("nofeeds.example", "") => ("nofeeds.html", "text/html"),
                (
                    "lantern.example" | "nofeeds.example" | "tidewater.example" | "almanac.example",
                    _,
                ) => return Err(NetError::Http(404)),
                _ => return Err(NetError::Offline),
            }
        };
        let body = std::fs::read(self.dir.join(file))
            .map_err(|e| NetError::Other(format!("{file}: {e}")))?;
        let is_feed = FEEDS.iter().any(|f| f.0 == file);
        Ok(Fetched::Body(Response {
            url: req.url.clone(),
            content_type: ctype.into(),
            body,
            etag: is_feed.then(|| ETAG.to_string()),
            last_modified: None,
        }))
    }
}

/// Subscribe to fixture feed `i` of [`FEEDS`] in `data` as if fetched at `fetched`, with the
/// oldest `read` articles marked read. Returns the feed's id.
pub fn seed_feed(data: &Path, i: usize, fetched: i64, read: usize) -> u32 {
    let (file, url, ctype) = FEEDS[i];
    let bytes = std::fs::read(fixture_dir().join(file)).expect("fixture");
    let parsed = feed::parse(&crate::text::decode(&bytes, ctype), url).expect("fixture feed");
    let mut subs = Subs::load(data);
    let id = subs
        .add(&parsed.title, url, &parsed.site_url)
        .expect("room for a feed");
    let (mut f, mut c) = (FeedFile::default(), Contents::new());
    store::merge(&mut f, &mut c, &parsed, fetched, 100);
    let n = f.entries.len();
    let mut by_age: Vec<usize> = (0..n).collect();
    by_age.sort_by_key(|&k| f.entries[k].published);
    for &k in by_age.iter().take(read) {
        f.entries[k].read = true;
    }
    store::save_feed(data, id, &f).expect("save");
    store::save_contents(data, id, &c).expect("save");
    let (unread, total) = store::counts(&f);
    let s = subs.get_mut(id).expect("just added");
    s.etag = Some(ETAG.into());
    s.last_ok = fetched;
    s.last_try = fetched;
    s.unread = unread;
    s.total = total;
    subs.save(data).expect("save");
    id
}

/// Build the app for a scene (unknown names give the feeds screen).
pub fn scene(env: &AppEnv, scene: &str) -> FeedsApp {
    let mut now = DEMO_NOW;
    let mut fetched = DEMO_NOW - 600;
    let mut fail = None;
    let mut wifi_off = false;
    let mut feeds = true;
    match scene {
        "offline" => {
            fetched = now - 5 * 3600;
            wifi_off = true;
        }
        "error" => {
            fetched = now - 2 * 3600;
            fail = Some(NetError::Http(503));
        }
        "clock" => now = 0,
        "empty" => feeds = false,
        _ => {}
    }
    let data = &env.data;
    let _ = std::fs::create_dir_all(data);
    let mut settings = Settings::default();
    if matches!(
        scene,
        "found" | "add" | "add-kb" | "notfound" | "browse" | "topic" | "words"
    ) {
        // Only one feed yet, so the search has something new to offer.
        seed_feed(data, 2, fetched, 1);
    } else if feeds {
        seed_feed(data, 0, fetched, 3);
        seed_feed(data, 1, fetched, 1);
        seed_feed(data, 2, fetched, 2);
        seed_feed(data, 3, fetched, 2);
    }
    if scene == "list" {
        settings.unread_only = false;
    }
    let _ = settings.save(data);
    let mut t = FixtureTransport::new(fixture_dir());
    if let Some(e) = fail {
        t = t.failing(e);
    }
    let clock: Arc<dyn Fn() -> i64 + Send + Sync> = Arc::new(move || now);
    let mut app = FeedsApp::new(env, Worker::new(Arc::new(t), clock.clone()), clock);
    if wifi_off {
        app.demo_wifi_off();
    }
    app.demo_directory(demo_directory());
    match scene {
        "browse" => app.demo_screen(Screen::Browse),
        "topic" => app.demo_screen(Screen::Topic(0)),
        "words" => app.demo_search("lantern notes"),
        "list" => app.demo_entries(Scope::All),
        "feed" => app.demo_entries(Scope::Feed(1)),
        "article" => app.demo_article(Scope::Feed(1), 0, 0),
        "article-2" => app.demo_article(Scope::Feed(1), 0, 1),
        "fulltext" => {
            app.demo_article(Scope::Feed(1), 1, 0);
            app.demo_full_text();
        }
        "add" => app.demo_screen(Screen::Add),
        "add-kb" => {
            app.demo_search("lantern.exa");
            app.demo_keyboard(true);
        }
        "found" => app.demo_search("lantern.example"),
        "notfound" => app.demo_search("nofeeds.example"),
        "info" => app.demo_screen(Screen::FeedInfo(1)),
        "confirm" => app.demo_screen(Screen::Confirm(1)),
        "settings" => app.demo_screen(Screen::Settings),
        _ => {}
    }
    app
}
