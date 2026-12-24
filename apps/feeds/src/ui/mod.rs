//! The Rosie UI of the feed reader: feeds, article list, article, add a feed (the feed
//! discoverer), the feed directory, feed details and settings. State and the fetch policy live here; `views`
//! builds widgets, `article` sets and pages article text.

pub mod article;
pub mod demo;
mod views;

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

use crate::date::{clock_is_set, fmt_age, fmt_date, hour_minute};
use crate::directory::{self, Entry, Topic};
use crate::discover::{DiscoverError, Found, Source};
use crate::html;
use crate::net::{system_unix, NetError};
use crate::opml;
use crate::store::{self, Contents, FeedFile, Settings, Subs};
use crate::worker::{Done, FeedReq, FetchError, Update, Worker};

use article::{Laid, Piece, Shared};

/// Feeds fetched longer ago than this are refreshed when the app opens.
const STALE_SECS: i64 = 1800;
/// A feed fetched less than this ago is skipped by a manual refresh.
const MANUAL_GAP_SECS: i64 = 60;
/// Tick interval (ms) while something runs or Wi-Fi is awaited, and otherwise.
const FAST_MS: u64 = 300;
const IDLE_MS: u64 = 1000;
/// How long after "Turn on Wi-Fi" a disconnected radio counts as still connecting.
const WIFI_WAIT_SECS: i64 = 60;
/// Most articles in one list.
const MAX_LIST: usize = 3000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Entries,
    Article,
    Add,
    /// The topics of the feed directory.
    Browse,
    /// The feeds of this topic of the directory.
    Topic(usize),
    /// Details of this feed.
    FeedInfo(u32),
    /// Asking whether to remove this feed.
    Confirm(u32),
    Settings,
}

/// Which articles the list shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Feed(u32),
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

/// Where a search for feeds stands.
#[derive(Clone, Debug)]
pub enum Phase {
    Idle,
    Searching(String),
    Results(String, Vec<Found>),
    /// Words, not an address: the feeds of the directory that match them.
    Listed(String, Vec<Entry>),
    Failed(String, DiscoverError),
    /// Wanted to search but the network is not usable yet.
    WaitNet(String, Net),
}

pub struct Add {
    pub query: String,
    pub cursor: usize,
    pub kb: KeyboardState,
    pub kb_open: bool,
    pub phase: Phase,
}

impl Add {
    fn new() -> Add {
        Add {
            query: String::new(),
            cursor: 0,
            kb: KeyboardState::default(),
            kb_open: true,
            phase: Phase::Idle,
        }
    }
}

/// One line of the article list (a snapshot: it does not move while the user reads).
#[derive(Clone, Debug)]
pub struct Row {
    pub feed: u32,
    pub key: String,
    pub title: String,
    pub sub: String,
    pub read: bool,
}

/// The article on screen.
pub struct Open {
    pub feed: u32,
    pub key: String,
    /// Its place in the list.
    pub index: usize,
    pub feed_title: String,
    pub url: String,
    pub pieces: Rc<Vec<Piece>>,
    /// Changes whenever `pieces` does.
    pub stamp: u64,
    pub page: usize,
    /// The text is the page's full text.
    pub full: bool,
    /// The full text is being fetched.
    pub loading: bool,
    /// One line under the buttons.
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Close,
    Back,
    /// Redraw as is (a USB keyboard was plugged in or out).
    Redraw,
    /// The state changed in a tick.
    Changed,
    PagePrev,
    PageNext,
    OpenAll,
    OpenFeed(u32),
    FeedInfo(u32),
    Refresh,
    WifiOn,
    OpenSettings,
    OpenAdd,
    /// 0: unread only, 1: all.
    Filter(usize),
    MarkAllRead,
    OpenEntry(usize),
    ToggleRead(usize),
    FullText,
    OpenInReader,
    KeepUnread,
    Key(KeyPress),
    FocusField(usize),
    RunSearch,
    Subscribe(usize),
    OpenBrowse,
    OpenTopic(usize),
    /// Subscribe to the directory's feed at this address.
    Pick(String),
    AskRemove(u32),
    ConfirmRemove(u32),
    RefreshFeed(u32),
    MarkFeedRead(u32),
    CycleRefreshOnOpen,
    CycleKeep,
    CycleTextSize,
    CycleFont,
    ImportOpml,
    ExportOpml,
}

/// A refresh in progress.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub total: usize,
    pub done: usize,
    pub new: usize,
    pub failed: usize,
}

/// Things only the demo scenes need at the first tick (they have no `Ctx` before it).
#[derive(Default)]
pub struct DemoStart {
    pub wifi_off: bool,
    pub search: Option<String>,
    pub full_text: bool,
}

pub struct FeedsApp {
    data: PathBuf,
    books: PathBuf,
    settings: Settings,
    subs: Subs,
    /// Article lists read from disk, by feed.
    files: HashMap<u32, FeedFile>,
    /// Feeds whose article list has unsaved read marks.
    dirty: HashSet<u32>,
    subs_dirty: bool,
    /// The bodies of the feed last read from.
    contents: Option<(u32, Contents)>,
    worker: Worker,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// Sim: wait for the worker inside a tick (the sim's clock is virtual, threads are not).
    sim: bool,
    screen: Screen,
    scope: Scope,
    /// Where feed details were opened from.
    info_from: Screen,
    rows: Rc<RefCell<Vec<Row>>>,
    home_page: usize,
    entries_page: usize,
    add_page: usize,
    browse_page: usize,
    topic_page: usize,
    /// The feed directory.
    directory: Rc<Vec<Topic>>,
    /// Where the directory was opened from.
    browse_from: Screen,
    /// The directory feed being fetched to subscribe to it.
    picking: Option<Entry>,
    sink: PageSink,
    open: Option<Open>,
    laid: Shared,
    stamp: u64,
    add: Add,
    /// Feeds to refresh as soon as the network can be used.
    want: Option<Vec<u32>>,
    refreshing: Option<Progress>,
    blocked: Option<Net>,
    clock_unset: bool,
    wifi_wait_until: i64,
    notice: Option<String>,
    started: bool,
    sig: String,
    utc_offset: i64,
    demo: DemoStart,
}

impl FeedsApp {
    /// Loads the settings and the subscriptions (two small files; no network).
    pub fn new(env: &AppEnv, worker: Worker, now: Arc<dyn Fn() -> i64 + Send + Sync>) -> FeedsApp {
        let data = env.data.clone();
        let subs = Subs::load(&data);
        store::prune(&data, &subs);
        FeedsApp {
            settings: Settings::load(&data),
            subs,
            data,
            books: env.books.clone(),
            files: HashMap::new(),
            dirty: HashSet::new(),
            subs_dirty: false,
            contents: None,
            worker,
            now,
            sim: env.platform == "sim",
            screen: Screen::Home,
            scope: Scope::All,
            info_from: Screen::Home,
            rows: Rc::new(RefCell::new(Vec::new())),
            home_page: 0,
            entries_page: 0,
            add_page: 0,
            browse_page: 0,
            topic_page: 0,
            directory: Rc::new(directory::topics().to_vec()),
            browse_from: Screen::Home,
            picking: None,
            sink: Rc::new(std::cell::Cell::new(None)),
            open: None,
            laid: Rc::new(RefCell::new(Laid::default())),
            stamp: 0,
            add: Add::new(),
            want: None,
            refreshing: None,
            blocked: None,
            clock_unset: false,
            wifi_wait_until: 0,
            notice: None,
            started: false,
            sig: String::new(),
            utc_offset: 0,
            demo: DemoStart::default(),
        }
    }

    /// The real transport and the system clock.
    pub fn from_env(env: &AppEnv) -> FeedsApp {
        FeedsApp::new(env, Worker::system(), Arc::new(system_unix))
    }

    // ---------------------------------------------------------- accessors (tests)

    pub fn screen(&self) -> Screen {
        self.screen
    }
    pub fn subs(&self) -> &Subs {
        &self.subs
    }
    pub fn settings(&self) -> &Settings {
        &self.settings
    }
    pub fn phase(&self) -> &Phase {
        &self.add.phase
    }
    pub fn rows(&self) -> Vec<Row> {
        self.rows.borrow().clone()
    }
    pub fn open(&self) -> Option<&Open> {
        self.open.as_ref()
    }
    /// The page of the open article and how many it has (as last laid out).
    pub fn article_pages(&self) -> (usize, usize) {
        let n = self.pages();
        (self.open.as_ref().map_or(0, |o| o.page.min(n - 1)), n)
    }
    /// The status line of the feeds screen.
    pub fn status_text(&self) -> String {
        self.home_status().0
    }
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }
    pub fn directory(&self) -> &[Topic] {
        &self.directory
    }

    // ---------------------------------------------------------- demo hooks

    pub fn demo_screen(&mut self, screen: Screen) {
        self.screen = screen;
    }
    pub fn demo_wifi_off(&mut self) {
        self.demo.wifi_off = true;
    }
    /// Open the add screen with `query` typed and search at the first tick.
    pub fn demo_search(&mut self, query: &str) {
        self.screen = Screen::Add;
        self.add.query = query.to_string();
        self.add.cursor = query.chars().count();
        self.add.kb_open = false;
        self.demo.search = Some(query.to_string());
    }
    /// Use this directory in place of the shipped one (made-up sites for scenes and tests).
    pub fn demo_directory(&mut self, topics: Vec<Topic>) {
        self.directory = Rc::new(topics);
    }
    pub fn demo_keyboard(&mut self, open: bool) {
        self.add.kb_open = open;
    }
    /// Show the article list of `scope`.
    pub fn demo_entries(&mut self, scope: Scope) {
        self.scope = scope;
        self.build_rows();
        self.screen = Screen::Entries;
    }
    /// Open article `index` of the list of `scope` on `page`.
    pub fn demo_article(&mut self, scope: Scope, index: usize, page: usize) {
        self.demo_entries(scope);
        self.open_entry(index);
        if let Some(o) = &mut self.open {
            o.page = page;
        }
    }
    /// Ask for the open article's full text at the first tick.
    pub fn demo_full_text(&mut self) {
        self.demo.full_text = true;
    }

    // ---------------------------------------------------------- data

    fn now(&self) -> i64 {
        (self.now)()
    }

    fn file(&mut self, id: u32) -> &mut FeedFile {
        let data = &self.data;
        self.files
            .entry(id)
            .or_insert_with(|| store::load_feed(data, id))
    }

    fn contents(&mut self, id: u32) -> &mut Contents {
        if self.contents.as_ref().map(|c| c.0) != Some(id) {
            self.contents = Some((id, store::load_contents(&self.data, id)));
        }
        &mut self.contents.as_mut().expect("just set").1
    }

    fn recount(&mut self, id: u32) {
        let (unread, total) = store::counts(self.file(id));
        if let Some(s) = self.subs.get_mut(id) {
            if (s.unread, s.total) != (unread, total) {
                s.unread = unread;
                s.total = total;
                self.subs_dirty = true;
            }
        }
    }

    /// Write what changed (read marks, counts). Cheap when nothing did.
    fn flush(&mut self) {
        for id in std::mem::take(&mut self.dirty) {
            if let Some(f) = self.files.get(&id) {
                let _ = store::save_feed(&self.data, id, f);
            }
        }
        if std::mem::take(&mut self.subs_dirty) {
            let _ = self.subs.save(&self.data);
        }
    }

    fn save_settings(&self) {
        let _ = self.settings.save(&self.data);
    }

    fn set_read(&mut self, feed: u32, key: &str, read: bool) {
        let f = self.file(feed);
        let Some(e) = f.entries.iter_mut().find(|e| e.key == key) else {
            return;
        };
        if e.read == read {
            return;
        }
        e.read = read;
        self.dirty.insert(feed);
        self.recount(feed);
        if let Some(r) = self
            .rows
            .borrow_mut()
            .iter_mut()
            .find(|r| r.feed == feed && r.key == key)
        {
            r.read = read;
        }
    }

    fn mark_feed_read(&mut self, feed: u32) {
        let f = self.file(feed);
        let mut any = false;
        for e in f.entries.iter_mut().filter(|e| !e.read) {
            e.read = true;
            any = true;
        }
        if any {
            self.dirty.insert(feed);
            self.recount(feed);
        }
        for r in self.rows.borrow_mut().iter_mut().filter(|r| r.feed == feed) {
            r.read = true;
        }
    }

    /// The article list for the scope and filter, newest first.
    fn build_rows(&mut self) {
        let now = self.now();
        let off = self.utc_offset;
        let unread_only = self.settings.unread_only;
        let feeds: Vec<(u32, String)> = match self.scope {
            Scope::All => self
                .subs
                .feeds
                .iter()
                .map(|f| (f.id, f.title.clone()))
                .collect(),
            Scope::Feed(id) => self
                .subs
                .get(id)
                .map(|f| (f.id, f.title.clone()))
                .into_iter()
                .collect(),
        };
        let single = matches!(self.scope, Scope::Feed(_));
        let mut all: Vec<(i64, Row)> = Vec::new();
        for (id, title) in feeds {
            for e in self
                .file(id)
                .entries
                .iter()
                .filter(|e| !(unread_only && e.read))
            {
                let age = fmt_age(e.published, now, off);
                let sub = if !single {
                    format!("{title} \u{b7} {age}")
                } else if e.author.is_empty() {
                    age
                } else {
                    format!("{} \u{b7} {age}", e.author)
                };
                all.push((
                    e.published,
                    Row {
                        feed: id,
                        key: e.key.clone(),
                        title: e.title.clone(),
                        sub,
                        read: e.read,
                    },
                ));
            }
        }
        all.sort_by_key(|r| std::cmp::Reverse(r.0));
        all.truncate(MAX_LIST);
        *self.rows.borrow_mut() = all.into_iter().map(|(_, r)| r).collect();
    }

    fn scope_title(&self) -> String {
        match self.scope {
            Scope::All => "All articles".into(),
            Scope::Feed(id) => self
                .subs
                .get(id)
                .map_or_else(|| "Feed".into(), |f| f.title.clone()),
        }
    }

    fn scope_unread(&self) -> usize {
        match self.scope {
            Scope::All => self.subs.unread(),
            Scope::Feed(id) => self.subs.get(id).map_or(0, |f| f.unread),
        }
    }

    // ---------------------------------------------------------- article

    /// The pieces of an article from its stored body.
    fn pieces_of(&mut self, feed: u32, key: &str) -> Option<(Vec<Piece>, String, bool)> {
        let now = self.now();
        let off = self.utc_offset;
        let feed_title = self.subs.get(feed)?.title.clone();
        let e = self
            .file(feed)
            .entries
            .iter()
            .find(|e| e.key == key)?
            .clone();
        let body = self.contents(feed).get(key).cloned().unwrap_or_default();
        let mut blocks = html::to_blocks(&body);
        // A page's own headline repeats the title set above the text.
        let same =
            |a: &str, b: &str| crate::text::squash(a).eq_ignore_ascii_case(&crate::text::squash(b));
        if matches!(blocks.first(), Some(html::Block::Heading(h)) if same(h, &e.title)) {
            blocks.remove(0);
        }
        if blocks.is_empty() {
            let hint = if e.url.is_empty() {
                "The feed gives no text for this article."
            } else {
                "The feed gives no text for this article. \u{201c}Full text\u{201d} gets it from the site."
            };
            blocks.push(html::Block::Quote(hint.into()));
        }
        let (h, m) = hour_minute(e.published, off);
        let mut meta = vec![feed_title];
        if !e.author.is_empty() {
            meta.push(e.author.clone());
        }
        meta.push(format!("{}, {h}:{m:02}", fmt_date(e.published, now, off)));
        Some((
            article::pieces(&e.title, &meta.join(" \u{b7} "), &blocks),
            e.url,
            e.full,
        ))
    }

    /// Show article `index` of the list and mark it read. False when there is none.
    fn open_entry(&mut self, index: usize) -> bool {
        let Some(row) = self.rows.borrow().get(index).cloned() else {
            return false;
        };
        let Some((pieces, url, full)) = self.pieces_of(row.feed, &row.key) else {
            return false;
        };
        self.set_read(row.feed, &row.key, true);
        self.stamp += 1;
        let feed_title = self
            .subs
            .get(row.feed)
            .map(|f| f.title.clone())
            .unwrap_or_default();
        self.open = Some(Open {
            feed: row.feed,
            key: row.key,
            index,
            feed_title,
            url,
            pieces: Rc::new(pieces),
            stamp: self.stamp,
            page: 0,
            full,
            loading: false,
            note: None,
        });
        self.screen = Screen::Article;
        true
    }

    /// Pages of the open article as last laid out (at least 1).
    fn pages(&self) -> usize {
        self.laid.borrow().pages.len().max(1)
    }

    fn turn(&mut self, forward: bool) -> Flow {
        let n = self.pages();
        let rows = self.rows.borrow().len();
        let Some(o) = &mut self.open else {
            return Flow::Stay;
        };
        let at = o.page.min(n - 1);
        o.note = None;
        if forward && at + 1 < n {
            o.page = at + 1;
        } else if !forward && at > 0 {
            o.page = at - 1;
        } else {
            // Past the end: the next article in the list (the previous one opens at its end).
            let next = if forward {
                o.index + 1
            } else {
                o.index.wrapping_sub(1)
            };
            if next >= rows || !self.open_entry(next) {
                return Flow::Stay;
            }
            if !forward {
                if let Some(o) = &mut self.open {
                    o.page = usize::MAX;
                }
            }
            return Flow::Redraw(Change::Screen);
        }
        Flow::Redraw(Change::Book)
    }

    fn full_text(&mut self, cx: &mut Ctx) -> Flow {
        let now = self.now();
        let net = self.check_net(cx);
        let Some(o) = &mut self.open else {
            return Flow::Stay;
        };
        if o.loading || o.url.is_empty() {
            return Flow::Stay;
        }
        if !clock_is_set(now) {
            o.note = Some(NetError::ClockNotSet.message());
        } else {
            match net {
                Net::Usable => {
                    self.worker.article(o.feed, o.key.clone(), o.url.clone());
                    o.loading = true;
                    o.note = None;
                }
                Net::Off => o.note = Some(
                    "Wi-Fi is off. Turn it on from the quick settings (swipe down from the top)."
                        .into(),
                ),
                Net::Waiting => {
                    o.note = Some("Wi-Fi is still connecting. Try again in a moment.".into())
                }
                Net::Down => o.note = Some("Not connected to Wi-Fi.".into()),
            }
        }
        Flow::Redraw(Change::Content)
    }

    /// Write the open article as an HTML file under `<books>/Feeds/` and hand it to Rosie's reader.
    fn open_in_reader(&mut self, cx: &mut Ctx) -> Flow {
        let Some(o) = &self.open else {
            return Flow::Stay;
        };
        let (feed, key, url, feed_title) =
            (o.feed, o.key.clone(), o.url.clone(), o.feed_title.clone());
        let Some(e) = self
            .file(feed)
            .entries
            .iter()
            .find(|e| e.key == key)
            .cloned()
        else {
            return Flow::Stay;
        };
        let body = self.contents(feed).get(&key).cloned().unwrap_or_default();
        let esc = crate::markup::escape;
        let mut doc = format!(
            "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>{}</title><meta name=\"author\" content=\"{}\"></head><body>\n<h1>{}</h1>\n<p><i>{}</i></p>\n",
            esc(&e.title),
            esc(if e.author.is_empty() { &feed_title } else { &e.author }),
            esc(&e.title),
            esc(&feed_title),
        );
        doc.push_str(&html::blocks_to_html(&html::to_blocks(&body)));
        if !url.is_empty() {
            doc.push_str(&format!("<hr>\n<p>{}</p>\n", esc(&url)));
        }
        doc.push_str("</body></html>\n");
        let dir = self
            .books
            .join("Feeds")
            .join(store::safe_name(&feed_title, 60));
        let path = dir.join(format!("{}.html", store::safe_name(&e.title, 80)));
        let written =
            std::fs::create_dir_all(&dir).and_then(|_| store::write_atomic(&path, doc.as_bytes()));
        if let Err(err) = written {
            eprintln!("feeds: {}: {err}", path.display());
            if let Some(o) = &mut self.open {
                o.note = Some("Could not save the article to the library.".into());
            }
            return Flow::Redraw(Change::Content);
        }
        self.flush();
        match cx.open_in_reader(&path) {
            Flow::Stay => {
                if let Some(o) = &mut self.open {
                    o.note = Some("Could not hand the article to the reader.".into());
                }
                Flow::Redraw(Change::Content)
            }
            f => f,
        }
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

    /// Start the refresh that is wanted, if the network allows. Returns whether anything
    /// visible changed.
    fn maintain(&mut self, cx: &mut Ctx) -> bool {
        let Some(ids) = self.want.clone() else {
            return self.blocked.take().is_some();
        };
        let now = self.now();
        if self.clock_unset {
            self.want = None;
            self.blocked = None;
            return true;
        }
        match self.check_net(cx) {
            Net::Usable => {
                let reqs: Vec<FeedReq> = ids
                    .iter()
                    .filter_map(|id| self.subs.get(*id))
                    .map(|f| FeedReq {
                        id: f.id,
                        url: f.url.clone(),
                        etag: f.etag.clone(),
                        last_modified: f.last_modified.clone(),
                    })
                    .collect();
                self.want = None;
                self.blocked = None;
                if reqs.is_empty() {
                    return true;
                }
                let p = self.refreshing.get_or_insert_with(Progress::default);
                p.total += reqs.len();
                for r in &reqs {
                    if let Some(s) = self.subs.get_mut(r.id) {
                        s.last_try = now;
                    }
                }
                self.worker.refresh(reqs);
                true
            }
            other => {
                let changed = self.blocked != Some(other);
                self.blocked = Some(other);
                changed
            }
        }
    }

    /// Ask for a refresh of the feeds tried longer than `older_than` seconds ago. False
    /// when none is that old.
    fn ask_refresh(&mut self, only: Option<u32>, older_than: i64) -> bool {
        let now = self.now();
        let busy = self.refreshing.is_some();
        let ids: Vec<u32> = self
            .subs
            .feeds
            .iter()
            .filter(|f| only.is_none_or(|id| id == f.id))
            // A last try "in the future" means the clock was wrong then: try again.
            .filter(|f| !(0..older_than).contains(&(now - f.last_try)) || f.error.is_some())
            .map(|f| f.id)
            .collect();
        if ids.is_empty() || busy {
            return false;
        }
        self.want = Some(ids);
        true
    }

    fn feed_done(&mut self, id: u32, result: Result<Update, FetchError>) {
        let now = self.now();
        let keep = self.settings.keep.count();
        if let Some(p) = &mut self.refreshing {
            p.done += 1;
        }
        if self.subs.get(id).is_none() {
            return; // removed while it was loading
        }
        let mut new = 0;
        let mut error = None;
        match result {
            Ok(Update::NotModified) => {}
            Ok(Update::Parsed {
                feed,
                etag,
                last_modified,
            }) => {
                // Bodies first, then the list: a crash between the two leaves bodies without
                // an article, which the next merge drops.
                let mut contents = std::mem::take(self.contents(id));
                let merged = store::merge(self.file(id), &mut contents, &feed, now, keep);
                if merged.changed {
                    let _ = store::save_contents(&self.data, id, &contents);
                    let _ = store::save_feed(&self.data, id, &self.files[&id]);
                    self.dirty.remove(&id);
                }
                *self.contents(id) = contents;
                new = merged.new;
                if let Some(s) = self.subs.get_mut(id) {
                    s.etag = etag;
                    s.last_modified = last_modified;
                    if s.site_url.is_empty() {
                        s.site_url = feed.site_url.clone();
                    }
                    // Imported without a name: the address stood in for it until now.
                    if s.title == crate::url::host_of(&s.url) && !feed.title.is_empty() {
                        s.title = feed.title.clone();
                    }
                }
                self.recount(id);
            }
            Err(e) => error = Some(e.message()),
        }
        if let Some(s) = self.subs.get_mut(id) {
            s.last_try = now;
            if error.is_none() {
                s.last_ok = now;
            }
            s.error = error.clone();
        }
        self.subs_dirty = true;
        if let Some(p) = &mut self.refreshing {
            p.new += new;
            p.failed += usize::from(error.is_some());
        }
    }

    fn article_done(&mut self, feed: u32, key: String, result: Result<String, FetchError>) {
        let is_open = self
            .open
            .as_ref()
            .is_some_and(|o| o.feed == feed && o.key == key);
        match result {
            Ok(body) => {
                if self.subs.get(feed).is_none() {
                    return;
                }
                let body = crate::text::clip_bytes(&body, store::MAX_BODY).to_string();
                self.contents(feed).insert(key.clone(), body);
                if let Some(e) = self.file(feed).entries.iter_mut().find(|e| e.key == key) {
                    e.full = true;
                }
                let contents = self.contents(feed).clone();
                let _ = store::save_contents(&self.data, feed, &contents);
                let _ = store::save_feed(&self.data, feed, &self.files[&feed]);
                self.dirty.remove(&feed);
                if is_open {
                    if let Some((pieces, _, _)) = self.pieces_of(feed, &key) {
                        self.stamp += 1;
                        if let Some(o) = &mut self.open {
                            o.pieces = Rc::new(pieces);
                            o.stamp = self.stamp;
                            o.page = 0;
                            o.full = true;
                            o.loading = false;
                            o.note = None;
                        }
                    }
                }
            }
            Err(e) => {
                if is_open {
                    if let Some(o) = &mut self.open {
                        o.loading = false;
                        o.note = Some(e.message());
                    }
                }
            }
        }
    }

    /// Take finished work from the worker. Returns whether anything visible changed.
    fn poll(&mut self) -> bool {
        let mut changed = false;
        for done in self.worker.poll() {
            changed = true;
            match done {
                Done::Feed { id, result } => self.feed_done(id, result),
                Done::Discovered { query, result } => {
                    if self.picking.as_ref().is_some_and(|e| e.url == query) {
                        self.picked(result);
                    } else if matches!(&self.add.phase, Phase::Searching(q) if *q == query) {
                        self.add_page = 0;
                        self.add.phase = match result {
                            Ok(found) => Phase::Results(query, found),
                            Err(e) => Phase::Failed(query, e),
                        };
                    }
                }
                Done::Article { feed, key, result } => self.article_done(feed, key, result),
            }
        }
        // The refresh ended: say what it brought.
        if let Some(p) = self.refreshing {
            if p.done >= p.total && self.worker.feeds_left() == 0 {
                self.refreshing = None;
                self.flush();
                self.notice = Some(match (p.new, p.failed) {
                    (0, 0) => "No new articles.".into(),
                    (0, f) => format!(
                        "No new articles. {f} of {} feeds could not be updated.",
                        p.total
                    ),
                    (1, 0) => "1 new article.".into(),
                    (n, 0) => format!("{n} new articles."),
                    (n, f) => format!(
                        "{n} new articles. {f} of {} feeds could not be updated.",
                        p.total
                    ),
                });
                if self.screen == Screen::Entries && p.new > 0 {
                    self.build_rows();
                    self.entries_page = 0;
                }
                changed = true;
            }
        }
        changed
    }

    fn begin_search(&mut self, cx: &mut Ctx) {
        let q = self.add.query.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.add_page = 0;
        if crate::url::from_input(&q).is_none() {
            // Words: look in the directory (no request is made).
            let hits: Vec<Entry> = directory::search(&self.directory, &q)
                .into_iter()
                .cloned()
                .collect();
            self.add.phase = Phase::Listed(q, hits);
            return;
        }
        self.picking = None;
        if !clock_is_set(self.now()) {
            self.add.phase = Phase::Failed(q, DiscoverError::Net(NetError::ClockNotSet));
            return;
        }
        match self.check_net(cx) {
            Net::Usable => {
                self.worker.discover(q.clone());
                self.add.phase = Phase::Searching(q);
            }
            other => self.add.phase = Phase::WaitNet(q, other),
        }
    }

    /// Subscribe to result `i` of the search, with the articles the search already fetched.
    fn subscribe(&mut self, i: usize) -> Flow {
        let Phase::Results(_, found) = &self.add.phase else {
            return Flow::Stay;
        };
        let Some(f) = found.get(i).cloned() else {
            return Flow::Stay;
        };
        if self.subs.by_url(&f.url).is_some() {
            return Flow::Stay;
        }
        let (title, url) = (f.title(), f.url.clone());
        self.subscribe_to(&title, &url, &f);
        Flow::Redraw(Change::Content)
    }

    /// Subscribe to the feed `f` under `title` and `url`, keeping the articles it came with.
    /// Says what happened in the notice.
    fn subscribe_to(&mut self, title: &str, url: &str, f: &Found) {
        let now = self.now();
        let known = self.subs.by_url(url).is_some();
        let Some(id) = self.subs.add(title, url, &f.feed.site_url) else {
            self.notice = Some(format!(
                "{} feeds are subscribed, the most there can be. Remove one to add another.",
                store::MAX_FEEDS
            ));
            return;
        };
        if known {
            return;
        }
        let keep = self.settings.keep.count();
        let (mut file, mut contents) = (FeedFile::default(), Contents::new());
        store::merge(&mut file, &mut contents, &f.feed, now, keep);
        let _ = store::save_contents(&self.data, id, &contents);
        let _ = store::save_feed(&self.data, id, &file);
        self.files.insert(id, file);
        self.contents = Some((id, contents));
        if let Some(s) = self.subs.get_mut(id) {
            // The validators belong to the address they came from.
            if crate::store::same_url(url, &f.url) {
                s.etag = f.etag.clone();
                s.last_modified = f.last_modified.clone();
            }
            s.last_ok = now;
            s.last_try = now;
        }
        self.recount(id);
        self.subs_dirty = true;
        self.flush();
        self.notice = Some(format!("Added {title}."));
    }

    /// Fetch a feed of the directory and subscribe to it.
    fn pick(&mut self, url: &str, cx: &mut Ctx) -> Flow {
        let content = Flow::Redraw(Change::Content);
        let entry = self
            .directory
            .iter()
            .flat_map(|t| &t.feeds)
            .find(|e| e.url == url)
            .cloned();
        let Some(entry) = entry else {
            return Flow::Stay;
        };
        if self.picking.is_some() || self.subs.by_url(url).is_some() {
            return Flow::Stay;
        }
        if self.subs.feeds.len() >= store::MAX_FEEDS {
            self.notice = Some(format!(
                "{} feeds are subscribed, the most there can be. Remove one to add another.",
                store::MAX_FEEDS
            ));
            return content;
        }
        if !clock_is_set(self.now()) {
            self.notice = Some(NetError::ClockNotSet.message());
            return content;
        }
        match self.check_net(cx) {
            Net::Usable => {
                // One search at a time: this one takes the place of a running one.
                if matches!(self.add.phase, Phase::Searching(_)) {
                    self.add.phase = Phase::Idle;
                }
                self.worker.discover(entry.url.clone());
                self.picking = Some(entry);
            }
            Net::Off => self.notice = Some("Wi-Fi is off. Turn it on from the quick settings (swipe down from the top), then tap the feed again.".into()),
            Net::Waiting => self.notice = Some("Wi-Fi is still connecting. Try again in a moment.".into()),
            Net::Down => self.notice = Some("Not connected to Wi-Fi.".into()),
        }
        content
    }

    /// The directory feed that was asked for has been fetched (or not).
    fn picked(&mut self, result: Result<Vec<Found>, DiscoverError>) {
        let Some(entry) = self.picking.take() else {
            return;
        };
        match result {
            // Only the address itself: the search also offers a site's other feeds.
            Ok(found) => match found.iter().find(|f| f.source == Source::Direct) {
                Some(f) => self.subscribe_to(&entry.name, &entry.url, f),
                None => {
                    self.notice = Some(format!(
                        "{} does not answer with a feed right now.",
                        entry.name
                    ))
                }
            },
            Err(e) => {
                self.notice = Some(format!(
                    "{} could not be added. {}",
                    entry.name,
                    e.message()
                ))
            }
        }
    }

    fn remove_feed(&mut self, id: u32) {
        if !self.subs.remove(id) {
            return;
        }
        store::remove_feed(&self.data, id);
        self.files.remove(&id);
        self.dirty.remove(&id);
        if self.contents.as_ref().is_some_and(|c| c.0 == id) {
            self.contents = None;
        }
        if self.scope == Scope::Feed(id) {
            self.scope = Scope::All;
        }
        self.subs_dirty = true;
        self.flush();
    }

    /// `.opml` files in the top folder of the storage and in the app's data folder.
    fn opml_files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for dir in [&self.books, &self.data] {
            let Ok(rd) = std::fs::read_dir(dir) else {
                continue;
            };
            for e in rd.flatten() {
                let p = e.path();
                let is_opml = p
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("opml"));
                if is_opml
                    && e.metadata()
                        .is_ok_and(|m| m.is_file() && m.len() <= 4 << 20)
                {
                    out.push(p);
                }
            }
        }
        out.sort();
        out
    }

    fn import_opml(&mut self) {
        let files = self.opml_files();
        if files.is_empty() {
            self.notice = Some("No .opml file found. Copy one to the top folder of the device storage (with Files, LocalSend or USB), then try again.".into());
            return;
        }
        let (mut added, mut seen, mut full) = (Vec::new(), 0, false);
        for p in &files {
            let Ok(bytes) = std::fs::read(p) else {
                continue;
            };
            for o in opml::parse(&crate::text::decode(&bytes, "")) {
                seen += 1;
                if self.subs.by_url(&o.url).is_some() {
                    continue;
                }
                match self.subs.add(&o.title, &o.url, &o.site_url) {
                    Some(id) => added.push(id),
                    None => full = true,
                }
            }
        }
        self.notice = Some(match (added.len(), seen, full) {
            (_, 0, _) => "The .opml file names no feeds.".into(),
            (0, _, false) => "Every feed in the .opml file is subscribed already.".into(),
            (n, _, true) => format!(
                "Added {n} feeds. The list is full ({} feeds); the rest were left out.",
                store::MAX_FEEDS
            ),
            (1, _, _) => "Added 1 feed. It is fetched when you refresh.".into(),
            (n, _, _) => format!("Added {n} feeds. They are fetched when you refresh."),
        });
        if !added.is_empty() {
            self.subs_dirty = true;
            self.flush();
            if self.refreshing.is_none() {
                self.want = Some(added);
            }
        }
    }

    fn export_opml(&mut self) {
        if self.subs.feeds.is_empty() {
            self.notice = Some("There are no feeds to export yet.".into());
            return;
        }
        let path = self.books.join("feeds.opml");
        let ok = std::fs::create_dir_all(&self.books)
            .and_then(|_| store::write_atomic(&path, opml::export(&self.subs.feeds).as_bytes()));
        self.notice = Some(match ok {
            Ok(()) => format!(
                "Saved {} feeds to feeds.opml in the top folder of the device storage.",
                self.subs.feeds.len()
            ),
            Err(_) => "Could not write feeds.opml.".into(),
        });
    }

    /// Everything a tick does. Returns whether something visible changed.
    fn on_tick(&mut self, cx: &mut Ctx) -> bool {
        let mut changed = false;
        self.utc_offset = i64::from(cx.platform_mut().clock.utc_offset());
        let unset = !clock_is_set(self.now());
        changed |= unset != self.clock_unset;
        self.clock_unset = unset;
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
            if std::mem::take(&mut self.demo.full_text) {
                let _ = self.full_text(cx);
            }
            if self.settings.refresh_on_open {
                self.ask_refresh(None, STALE_SECS);
            }
            changed = true;
        }
        changed |= self.poll();
        if let Phase::WaitNet(..) = self.add.phase {
            let before = format!("{:?}", self.add.phase);
            self.begin_search(cx);
            changed |= before != format!("{:?}", self.add.phase);
        }
        changed |= self.maintain(cx);
        if self.sim {
            // The sim's clock is virtual but the worker threads are real: let them finish.
            for _ in 0..5000 {
                changed |= self.poll();
                if !self.worker.busy() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        self.flush();
        // Ages move with time; the search says what it is doing.
        let sig = match self.screen {
            Screen::Home => self.home_status().0,
            Screen::Add => self.worker.progress(),
            _ => String::new(),
        };
        if sig != self.sig {
            self.sig = sig;
            changed = true;
        }
        changed
    }

    // ---------------------------------------------------------- status

    /// The status line of the feeds screen, and whether a "Turn on Wi-Fi" button goes with it.
    fn home_status(&self) -> (String, bool) {
        if self.subs.feeds.is_empty() {
            return (String::new(), false);
        }
        if let Some(n) = &self.notice {
            return (n.clone(), false);
        }
        if self.clock_unset {
            return ("The device clock is not set, so feeds cannot be fetched. Set the date and time in Rosie\u{2019}s settings.".into(), false);
        }
        if let Some(p) = self.refreshing {
            return (
                format!(
                    "Updating\u{2026} {} of {}",
                    (p.done + 1).min(p.total),
                    p.total
                ),
                false,
            );
        }
        match self.blocked {
            Some(Net::Off) => return ("Wi-Fi is off. Showing saved articles.".into(), true),
            Some(Net::Waiting) => return ("Waiting for Wi-Fi\u{2026}".into(), false),
            Some(Net::Down) => {
                return (
                    "Not connected to Wi-Fi. Showing saved articles.".into(),
                    false,
                )
            }
            _ => {}
        }
        let now = self.now();
        let last = self.subs.feeds.iter().map(|f| f.last_ok).max().unwrap_or(0);
        let failed = self.subs.feeds.iter().filter(|f| f.error.is_some()).count();
        let mut s = if last == 0 {
            "Not fetched yet. Tap Refresh.".to_string()
        } else {
            format!("Updated {}.", fmt_age(last, now, self.utc_offset))
        };
        if failed == 1 {
            s.push_str(" 1 feed could not be updated.");
        } else if failed > 1 {
            s.push_str(&format!(" {failed} feeds could not be updated."));
        }
        (s, false)
    }

    fn page_count(&self) -> usize {
        self.sink.get().map_or(1, |i| i.pages)
    }

    fn list_page(&mut self) -> Option<&mut usize> {
        match self.screen {
            Screen::Home => Some(&mut self.home_page),
            Screen::Entries => Some(&mut self.entries_page),
            Screen::Add => Some(&mut self.add_page),
            Screen::Browse => Some(&mut self.browse_page),
            Screen::Topic(_) => Some(&mut self.topic_page),
            _ => None,
        }
    }

    fn goto(&mut self, s: Screen) -> Flow {
        self.screen = s;
        self.sink.set(None);
        Flow::Redraw(Change::Screen)
    }

    fn turn_on_wifi(&mut self, cx: &mut Ctx) {
        let now = self.now();
        if let Some(w) = cx.platform_mut().wifi.as_mut() {
            let _ = w.set_enabled(true);
        }
        self.wifi_wait_until = now + WIFI_WAIT_SECS;
        self.blocked = Some(Net::Waiting);
        if self.want.is_none() {
            self.ask_refresh(None, MANUAL_GAP_SECS);
        }
        self.maintain(cx);
        if matches!(self.add.phase, Phase::WaitNet(..)) {
            self.begin_search(cx);
        }
    }

    fn back(&mut self) -> Flow {
        match self.screen {
            Screen::Home => {
                self.flush();
                Flow::Exit(0)
            }
            Screen::Article => {
                self.open = None;
                self.goto(Screen::Entries)
            }
            Screen::FeedInfo(_) => {
                let to = if self.info_from == Screen::Entries {
                    Screen::Entries
                } else {
                    Screen::Home
                };
                self.goto(to)
            }
            Screen::Confirm(id) => self.goto(Screen::FeedInfo(id)),
            Screen::Topic(_) => self.goto(Screen::Browse),
            Screen::Browse => {
                let to = if self.browse_from == Screen::Add {
                    Screen::Add
                } else {
                    Screen::Home
                };
                self.goto(to)
            }
            Screen::Entries | Screen::Add | Screen::Settings => self.goto(Screen::Home),
        }
    }
}

impl FeedsApp {
    fn handle(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        let content = Flow::Redraw(Change::Content);
        match msg {
            Msg::Close => {
                self.flush();
                Flow::Exit(0)
            }
            Msg::Redraw => Flow::Redraw(Change::Screen),
            Msg::Changed => content,
            Msg::Back => self.back(),
            Msg::PagePrev | Msg::PageNext if self.screen == Screen::Article => {
                self.turn(msg == Msg::PageNext)
            }
            Msg::PagePrev => {
                let Some(p) = self.list_page() else {
                    return Flow::Stay;
                };
                if *p == 0 {
                    return Flow::Stay;
                }
                *p -= 1;
                content
            }
            Msg::PageNext => {
                let last = self.page_count().saturating_sub(1);
                let Some(p) = self.list_page() else {
                    return Flow::Stay;
                };
                if *p >= last {
                    return Flow::Stay;
                }
                *p += 1;
                content
            }
            Msg::OpenAll | Msg::OpenFeed(_) => {
                self.scope = if let Msg::OpenFeed(id) = msg {
                    Scope::Feed(id)
                } else {
                    Scope::All
                };
                self.build_rows();
                self.entries_page = 0;
                self.goto(Screen::Entries)
            }
            Msg::FeedInfo(id) => {
                if self.subs.get(id).is_none() {
                    return Flow::Stay;
                }
                self.info_from = self.screen;
                self.goto(Screen::FeedInfo(id))
            }
            Msg::Refresh => {
                if self.refreshing.is_some() {
                    return Flow::Stay;
                }
                if self.clock_unset {
                    return content; // the status line says why
                }
                let only = match (self.screen, self.scope) {
                    (Screen::Entries, Scope::Feed(id)) => Some(id),
                    _ => None,
                };
                if !self.ask_refresh(only, MANUAL_GAP_SECS) {
                    self.notice = Some("Up to date.".into());
                    return content;
                }
                self.maintain(cx);
                content
            }
            Msg::RefreshFeed(id) => {
                if self.refreshing.is_none() && self.ask_refresh(Some(id), 0) {
                    self.maintain(cx);
                }
                content
            }
            Msg::WifiOn => {
                self.turn_on_wifi(cx);
                content
            }
            Msg::OpenSettings => self.goto(Screen::Settings),
            Msg::OpenAdd => {
                self.add = Add::new();
                self.add_page = 0;
                self.goto(Screen::Add)
            }
            Msg::Filter(i) => {
                let unread_only = i == 0;
                if self.settings.unread_only == unread_only {
                    return Flow::Stay;
                }
                self.settings.unread_only = unread_only;
                self.save_settings();
                self.build_rows();
                self.entries_page = 0;
                content
            }
            Msg::MarkAllRead => {
                let feeds: Vec<u32> = match self.scope {
                    Scope::All => self.subs.feeds.iter().map(|f| f.id).collect(),
                    Scope::Feed(id) => vec![id],
                };
                for id in feeds {
                    self.mark_feed_read(id);
                }
                self.flush();
                content
            }
            Msg::MarkFeedRead(id) => {
                self.mark_feed_read(id);
                self.flush();
                content
            }
            Msg::OpenEntry(i) => {
                if self.open_entry(i) {
                    self.sink.set(None);
                    Flow::Redraw(Change::Screen)
                } else {
                    Flow::Stay
                }
            }
            Msg::ToggleRead(i) => {
                let Some(row) = self.rows.borrow().get(i).cloned() else {
                    return Flow::Stay;
                };
                self.set_read(row.feed, &row.key, !row.read);
                content
            }
            Msg::KeepUnread => {
                let Some((feed, key)) = self.open.as_ref().map(|o| (o.feed, o.key.clone())) else {
                    return Flow::Stay;
                };
                self.set_read(feed, &key, false);
                self.open = None;
                self.goto(Screen::Entries)
            }
            Msg::FullText => self.full_text(cx),
            Msg::OpenInReader => self.open_in_reader(cx),
            Msg::FocusField(i) => {
                self.add.kb_open = true;
                self.add.cursor = i.min(self.add.query.chars().count());
                Flow::Redraw(Change::Screen)
            }
            Msg::Key(k) => {
                let (mut kb, mut cur) = (self.add.kb, self.add.cursor);
                let out = kb.apply_at(k, &mut self.add.query, &mut cur);
                self.add.kb = kb;
                self.add.cursor = cur;
                match out {
                    Some(KeyPress::Enter) => {
                        self.add.kb_open = false;
                        self.begin_search(cx);
                        return Flow::Redraw(Change::Screen);
                    }
                    Some(KeyPress::Hide) => {
                        self.add.kb_open = false;
                        return Flow::Redraw(Change::Screen);
                    }
                    _ => {}
                }
                content
            }
            Msg::RunSearch => {
                self.add.kb_open = false;
                self.begin_search(cx);
                Flow::Redraw(Change::Screen)
            }
            Msg::Subscribe(i) => self.subscribe(i),
            Msg::OpenBrowse => {
                self.browse_from = self.screen;
                self.browse_page = 0;
                self.goto(Screen::Browse)
            }
            Msg::OpenTopic(i) => {
                if i >= self.directory.len() {
                    return Flow::Stay;
                }
                self.topic_page = 0;
                self.goto(Screen::Topic(i))
            }
            Msg::Pick(url) => self.pick(&url, cx),
            Msg::AskRemove(id) => self.goto(Screen::Confirm(id)),
            Msg::ConfirmRemove(id) => {
                let title = self
                    .subs
                    .get(id)
                    .map(|f| f.title.clone())
                    .unwrap_or_default();
                self.remove_feed(id);
                self.notice = Some(format!("Removed {title}."));
                self.home_page = 0;
                self.goto(Screen::Home)
            }
            Msg::CycleRefreshOnOpen => {
                self.settings.refresh_on_open = !self.settings.refresh_on_open;
                self.save_settings();
                content
            }
            Msg::CycleKeep => {
                self.settings.keep = self.settings.keep.next();
                self.save_settings();
                content
            }
            Msg::CycleTextSize => {
                self.settings.text_size = self.settings.text_size.next();
                self.save_settings();
                content
            }
            Msg::CycleFont => {
                self.settings.serif = !self.settings.serif;
                self.save_settings();
                content
            }
            Msg::ImportOpml => {
                self.import_opml();
                content
            }
            Msg::ExportOpml => {
                self.export_opml();
                content
            }
        }
    }
}

impl RosieApp for FeedsApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        match self.screen {
            Screen::Home => self.home_view(cx),
            Screen::Entries => self.entries_view(cx),
            Screen::Article => self.article_view(cx),
            Screen::Add => self.add_view(cx),
            Screen::Browse => self.browse_view(cx),
            Screen::Topic(i) => self.topic_view(cx, i),
            Screen::FeedInfo(id) => self.info_view(cx, id),
            Screen::Confirm(id) => self.confirm_view(cx, id),
            Screen::Settings => self.settings_view(cx),
        }
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        if !matches!(msg, Msg::Changed | Msg::Redraw) {
            self.notice = None;
        }
        let flow = self.handle(msg, cx);
        // Read marks are written at once: the app can be closed from outside at any time.
        self.flush();
        flow
    }
    /// A USB keyboard types the address while the field is open; otherwise the default
    /// (page keys, Esc = Back).
    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        if self.screen == Screen::Add && self.add.kb_open && key.down {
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
            // Home leaves; read marks are written first.
            (Key::Home, _) => Some(Msg::Close),
            (
                Key::PageForward,
                Screen::Home
                | Screen::Entries
                | Screen::Add
                | Screen::Browse
                | Screen::Topic(_)
                | Screen::Article,
            ) => Some(Msg::PageNext),
            (
                Key::PageBack,
                Screen::Home
                | Screen::Entries
                | Screen::Add
                | Screen::Browse
                | Screen::Topic(_)
                | Screen::Article,
            ) => Some(Msg::PagePrev),
            _ => None,
        }
    }

    fn swipe(&mut self, dir: Dir, _cx: &mut Ctx) -> Option<Msg> {
        if !matches!(
            self.screen,
            Screen::Home
                | Screen::Entries
                | Screen::Add
                | Screen::Browse
                | Screen::Topic(_)
                | Screen::Article
        ) {
            return None;
        }
        match dir {
            Dir::Left => Some(Msg::PageNext),
            Dir::Right => Some(Msg::PagePrev),
            _ => None,
        }
    }

    fn tick(&mut self, cx: &mut Ctx) -> Option<Msg> {
        self.on_tick(cx).then_some(Msg::Changed)
    }

    fn tick_every(&self) -> Option<Duration> {
        let waiting = matches!(self.blocked, Some(Net::Waiting))
            || matches!(self.add.phase, Phase::WaitNet(..))
            || self.want.is_some();
        let fast = !self.started || self.worker.busy() || waiting || self.refreshing.is_some();
        // The SDK schedules the next tick with the interval read before the previous one, so a
        // long idle interval would delay the result of something the user just asked for.
        Some(Duration::from_millis(if fast { FAST_MS } else { IDLE_MS }))
    }
}
