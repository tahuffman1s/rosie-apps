//! The background worker: the UI never blocks on the network. It hands the [`Worker`] work
//! (refresh these feeds, find the feeds of a site, get an article's full text) and polls for
//! [`Done`]. Fetching and parsing both run on worker threads.

use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use crate::date::clock_is_set;
use crate::discover::{self, DiscoverError, Found};
use crate::feed::{self, ParsedFeed};
use crate::html;
use crate::net::{self, Fetched, NetError, Request, Transport, MAX_FEED, MAX_PAGE};

/// Feeds fetched at the same time during a refresh.
const PARALLEL: usize = 3;

/// Why getting a feed or an article failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    Net(NetError),
    /// The address answered, but not with a feed.
    NotAFeed,
    /// The page has no text this app can show.
    NoText,
}

impl FetchError {
    /// A short text for the user.
    pub fn message(&self) -> String {
        match self {
            FetchError::Net(e) => e.message(),
            FetchError::NotAFeed => "The address no longer answers with a feed.".into(),
            FetchError::NoText => {
                "This page has no text the app can show here. It may need a browser.".into()
            }
        }
    }
}

/// A feed to refresh.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedReq {
    pub id: u32,
    pub url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// What a refresh of one feed brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Update {
    /// The server says nothing changed since the last fetch.
    NotModified,
    Parsed {
        feed: ParsedFeed,
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

/// A finished piece of work.
#[derive(Debug)]
pub enum Done {
    Feed {
        id: u32,
        result: Result<Update, FetchError>,
    },
    /// The search for `query` ended (results of a superseded search are never reported).
    Discovered {
        query: String,
        result: Result<Vec<Found>, DiscoverError>,
    },
    /// The full text of an article, as simple HTML.
    Article {
        feed: u32,
        key: String,
        result: Result<String, FetchError>,
    },
}

enum Msg {
    Done(Done),
    Discovered(u64, String, Result<Vec<Found>, DiscoverError>),
}

#[derive(Default)]
struct State {
    /// Feeds queued or in flight.
    feeds_left: usize,
    /// Sequence of the newest search; older results are dropped.
    search_seq: u64,
    search_running: bool,
    articles: usize,
    /// What the search is doing, for the screen.
    progress: String,
}

/// Runs work on background threads. Cheap to poll every frame.
pub struct Worker {
    transport: Arc<dyn Transport>,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    tx: Sender<Msg>,
    rx: Mutex<Receiver<Msg>>,
    state: Arc<Mutex<State>>,
}

/// Fetch and parse one feed.
pub fn fetch_feed(
    t: &dyn Transport,
    now: &dyn Fn() -> i64,
    req: &FeedReq,
) -> Result<Update, FetchError> {
    if !clock_is_set(now()) && req.url.starts_with("https://") {
        return Err(FetchError::Net(NetError::ClockNotSet));
    }
    let r = Request {
        url: req.url.clone(),
        etag: req.etag.clone(),
        last_modified: req.last_modified.clone(),
        max_bytes: MAX_FEED,
    };
    match t.get(&r).map_err(FetchError::Net)? {
        Fetched::NotModified => Ok(Update::NotModified),
        Fetched::Body(resp) => {
            let feed = feed::parse(&resp.text(), &resp.url).map_err(|_| FetchError::NotAFeed)?;
            Ok(Update::Parsed {
                feed,
                etag: resp.etag,
                last_modified: resp.last_modified,
            })
        }
    }
}

/// Fetch a page and take its readable part, as simple HTML.
pub fn fetch_article(
    t: &dyn Transport,
    now: &dyn Fn() -> i64,
    url: &str,
) -> Result<String, FetchError> {
    if !clock_is_set(now()) && url.starts_with("https://") {
        return Err(FetchError::Net(NetError::ClockNotSet));
    }
    let resp = net::get(t, url, MAX_PAGE).map_err(FetchError::Net)?;
    let blocks = html::extract_article(&resp.text());
    if blocks.is_empty() {
        return Err(FetchError::NoText);
    }
    Ok(html::blocks_to_html(&blocks))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Worker {
    /// A worker using `transport`, with `now` giving the device's unix time.
    pub fn new(transport: Arc<dyn Transport>, now: Arc<dyn Fn() -> i64 + Send + Sync>) -> Worker {
        let (tx, rx) = channel();
        Worker {
            transport,
            now,
            tx,
            rx: Mutex::new(rx),
            state: Arc::new(Mutex::new(State::default())),
        }
    }

    /// A worker with the real transport and system clock.
    pub fn system() -> Worker {
        Worker::new(
            Arc::new(net::UreqTransport::new()),
            Arc::new(net::system_unix),
        )
    }

    /// Refresh these feeds, a few at a time. Each one is reported as [`Done::Feed`].
    pub fn refresh(&self, feeds: Vec<FeedReq>) {
        if feeds.is_empty() {
            return;
        }
        lock(&self.state).feeds_left += feeds.len();
        let threads = feeds.len().min(PARALLEL);
        let queue = Arc::new(Mutex::new(VecDeque::from(feeds)));
        for _ in 0..threads {
            let (t, now, tx, q) = (
                self.transport.clone(),
                self.now.clone(),
                self.tx.clone(),
                queue.clone(),
            );
            let work = move || loop {
                let Some(req) = lock(&q).pop_front() else {
                    break;
                };
                let result = fetch_feed(t.as_ref(), now.as_ref(), &req);
                if tx
                    .send(Msg::Done(Done::Feed { id: req.id, result }))
                    .is_err()
                {
                    break;
                }
            };
            if std::thread::Builder::new()
                .name("feeds-refresh".into())
                .spawn(work)
                .is_err()
            {
                // No thread: this one's share is reported as failed so nothing waits forever.
                let (tx, q) = (self.tx.clone(), queue.clone());
                while let Some(req) = lock(&q).pop_front() {
                    let _ = tx.send(Msg::Done(Done::Feed {
                        id: req.id,
                        result: Err(FetchError::Net(NetError::Other(
                            "could not start a thread".into(),
                        ))),
                    }));
                }
            }
        }
    }

    /// Find the feeds behind what the user typed. A new search supersedes an older one.
    pub fn discover(&self, query: String) {
        let seq = {
            let mut st = lock(&self.state);
            st.search_seq += 1;
            st.search_running = true;
            st.progress.clear();
            st.search_seq
        };
        let (t, tx, state, q) = (
            self.transport.clone(),
            self.tx.clone(),
            self.state.clone(),
            query.clone(),
        );
        let work = move || {
            let progress = |text: String| {
                let mut st = lock(&state);
                if st.search_seq == seq {
                    st.progress = text;
                }
            };
            let r = discover::discover(t.as_ref(), &q, &progress);
            let _ = tx.send(Msg::Discovered(seq, q, r));
        };
        if std::thread::Builder::new()
            .name("feeds-discover".into())
            .spawn(work)
            .is_err()
        {
            let _ = self.tx.send(Msg::Discovered(
                seq,
                query,
                Err(DiscoverError::Net(NetError::Other(
                    "could not start a thread".into(),
                ))),
            ));
        }
    }

    /// Get the full text of an article from its page.
    pub fn article(&self, feed: u32, key: String, url: String) {
        lock(&self.state).articles += 1;
        let (t, now, tx, k) = (
            self.transport.clone(),
            self.now.clone(),
            self.tx.clone(),
            key.clone(),
        );
        let work = move || {
            let result = fetch_article(t.as_ref(), now.as_ref(), &url);
            let _ = tx.send(Msg::Done(Done::Article {
                feed,
                key: k,
                result,
            }));
        };
        if std::thread::Builder::new()
            .name("feeds-article".into())
            .spawn(work)
            .is_err()
        {
            let _ = self.tx.send(Msg::Done(Done::Article {
                feed,
                key,
                result: Err(FetchError::Net(NetError::Other(
                    "could not start a thread".into(),
                ))),
            }));
        }
    }

    /// Finished work since the last call; never blocks.
    pub fn poll(&self) -> Vec<Done> {
        let msgs: Vec<Msg> = {
            let rx = lock(&self.rx);
            std::iter::from_fn(|| rx.try_recv().ok()).collect()
        };
        let mut out = Vec::new();
        let mut st = lock(&self.state);
        for m in msgs {
            match m {
                Msg::Done(d) => {
                    match &d {
                        Done::Feed { .. } => st.feeds_left = st.feeds_left.saturating_sub(1),
                        Done::Article { .. } => st.articles = st.articles.saturating_sub(1),
                        Done::Discovered { .. } => {}
                    }
                    out.push(d);
                }
                Msg::Discovered(seq, query, result) if seq == st.search_seq => {
                    st.search_running = false;
                    st.progress.clear();
                    out.push(Done::Discovered { query, result });
                }
                Msg::Discovered(..) => {}
            }
        }
        out
    }

    /// Whether anything is still running.
    pub fn busy(&self) -> bool {
        let st = lock(&self.state);
        st.feeds_left > 0 || st.search_running || st.articles > 0
    }

    /// Feeds of a refresh not reported yet.
    pub fn feeds_left(&self) -> usize {
        lock(&self.state).feeds_left
    }

    /// What the running search is doing ("" when none runs or it has not said yet).
    pub fn progress(&self) -> String {
        lock(&self.state).progress.clone()
    }
}
