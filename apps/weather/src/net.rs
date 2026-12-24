//! HTTPS transport and the background worker. The UI never blocks: it hands the [`Worker`] a
//! [`Job`] and polls for [`Done`]; fetching and parsing both run on worker threads.

use std::io::Read;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::api::{self, ApiError, MAX_BODY, MAX_GEO_BODY};
use crate::model::{Forecast, Place};
use crate::time::clock_is_set;

/// Largest error body read from a failed request (bytes).
const MAX_ERROR_BODY: usize = 16 << 10;

/// Why a request failed before there was a usable body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    /// No route, DNS failure or refused connection.
    Offline,
    /// The device clock is not set, so certificates cannot be checked.
    ClockNotSet,
    Timeout,
    /// The server answered with an error status (`reason` from Open-Meteo's error body).
    Http {
        status: u16,
        reason: Option<String>,
    },
    TooLarge,
    Tls(String),
    Other(String),
}

impl NetError {
    /// A short text for the user.
    pub fn message(&self) -> String {
        match self {
            NetError::Offline => "No connection. Check Wi-Fi.".into(),
            NetError::ClockNotSet => "The device clock is not set, so secure connections fail. Set the date and time in Settings.".into(),
            NetError::Timeout => "Open-Meteo did not answer in time.".into(),
            NetError::Http { status: 429, .. } => "Open-Meteo refused the request (error 429: too many requests). Try again later.".into(),
            NetError::Http { status, reason: Some(r) } if *status < 500 => format!("Open-Meteo refused the request (error {status}): {r}"),
            NetError::Http { status, .. } if *status >= 500 => format!("Open-Meteo is having trouble (error {status}). Try again later."),
            NetError::Http { status, .. } => format!("Open-Meteo refused the request (error {status})."),
            NetError::TooLarge => "Open-Meteo sent more data than expected.".into(),
            NetError::Tls(t) if is_cert_date_text(&t.to_ascii_lowercase()) => {
                "The secure connection failed: the server's certificate does not match the device's date. Check the date and time in Settings.".into()
            }
            NetError::Tls(_) => "The secure connection to Open-Meteo failed.".into(),
            NetError::Other(_) => "The request failed.".into(),
        }
    }
}

/// Fetches a URL's body, at most `max_bytes` of it.
pub trait Transport: Send + Sync {
    fn get(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, NetError>;
}

/// The device's unix time now (0 if the system clock is before 1970).
pub fn system_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The real transport: ureq with rustls.
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqTransport {
    /// An agent with 10 s connect, 20 s read and 30 s overall timeouts.
    pub fn new() -> UreqTransport {
        let agent = ureq::AgentBuilder::new()
            .user_agent(concat!(
                "rosie-weather/",
                env!("CARGO_PKG_VERSION"),
                " (+https://github.com/tahuffman1s/rosie-apps)"
            ))
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(20))
            .timeout(Duration::from_secs(30))
            .build();
        UreqTransport { agent }
    }
}

/// Read at most `max` bytes; None when there is more.
fn read_bounded(r: impl Read, max: usize) -> Result<Option<Vec<u8>>, NetError> {
    let mut v = Vec::new();
    r.take(max as u64 + 1)
        .read_to_end(&mut v)
        .map_err(|e| classify_text(&e.to_string(), system_unix()))?;
    Ok((v.len() <= max).then_some(v))
}

/// Whether error text looks like a TLS / certificate problem.
fn is_tls_text(lower: &str) -> bool {
    [
        "certificate",
        "tls",
        "handshake",
        "notvalidyet",
        "expired",
        "not valid",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

/// Whether error text looks like a certificate-date problem (what a wrong clock causes).
fn is_cert_date_text(lower: &str) -> bool {
    ["notvalidyet", "expired", "not valid"]
        .iter()
        .any(|k| lower.contains(k))
}

/// Classify an error from its text alone (timeouts, TLS, anything else).
fn classify_text(text: &str, unix: i64) -> NetError {
    let lower = text.to_ascii_lowercase();
    if is_tls_text(&lower) {
        if is_cert_date_text(&lower) && !clock_is_set(unix) {
            return NetError::ClockNotSet;
        }
        return NetError::Tls(text.to_string());
    }
    if lower.contains("timed out") || lower.contains("timeout") || lower.contains("would block") {
        return NetError::Timeout;
    }
    NetError::Other(text.to_string())
}

/// Map a ureq transport failure (kind and message) to a [`NetError`].
fn classify_transport(kind: ureq::ErrorKind, text: &str, unix: i64) -> NetError {
    match classify_text(text, unix) {
        NetError::Other(_)
            if matches!(
                kind,
                ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed
            ) =>
        {
            NetError::Offline
        }
        e => e,
    }
}

/// Map a ureq error; for a status error, read its body (bounded) for Open-Meteo's reason.
fn map_ureq(e: ureq::Error) -> NetError {
    match e {
        ureq::Error::Status(status, resp) => {
            let body = read_bounded(resp.into_reader(), MAX_ERROR_BODY)
                .ok()
                .flatten();
            NetError::Http {
                status,
                reason: body.and_then(|b| api::parse_api_error(&b)),
            }
        }
        ureq::Error::Transport(t) => classify_transport(t.kind(), &t.to_string(), system_unix()),
    }
}

impl Transport for UreqTransport {
    fn get(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, NetError> {
        if !clock_is_set(system_unix()) {
            return Err(NetError::ClockNotSet);
        }
        let resp = self.agent.get(url).call().map_err(map_ureq)?;
        read_bounded(resp.into_reader(), max_bytes)?.ok_or(NetError::TooLarge)
    }
}

/// Why a fetch-and-parse failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    Net(NetError),
    Api(ApiError),
}

impl FetchError {
    /// A short text for the user.
    pub fn message(&self) -> String {
        match self {
            FetchError::Net(e) => e.message(),
            FetchError::Api(e) => e.message(),
        }
    }
}

/// Work for the worker.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Forecast(Place),
    Search(String),
}

/// A finished job.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // short-lived, handed straight to the UI
pub enum Done {
    Forecast(Place, Result<Forecast, FetchError>),
    Search(String, Result<Vec<Place>, FetchError>),
}

/// What a worker thread reports back (search results carry the sequence they were asked in).
#[allow(clippy::large_enum_variant)]
enum Msg {
    Forecast(Place, Result<Forecast, FetchError>),
    Search(u64, String, Result<Vec<Place>, FetchError>),
}

#[derive(Default)]
struct State {
    /// Places with a forecast request running.
    in_flight: Vec<Place>,
    /// Sequence of the newest search; older results are dropped.
    search_seq: u64,
    search_running: bool,
}

/// Runs jobs on background threads. Cheap to poll every frame.
pub struct Worker {
    transport: Arc<dyn Transport>,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    tx: Sender<Msg>,
    rx: Mutex<Receiver<Msg>>,
    state: Mutex<State>,
}

/// Whether two places are the same forecast request (same cache key).
fn same_place(a: &Place, b: &Place) -> bool {
    crate::cache::file_name(a) == crate::cache::file_name(b)
}

fn fetch_forecast(
    t: &dyn Transport,
    now: &dyn Fn() -> i64,
    place: &Place,
) -> Result<Forecast, FetchError> {
    if !clock_is_set(now()) {
        return Err(FetchError::Net(NetError::ClockNotSet));
    }
    let bytes = t
        .get(&api::forecast_url(place), MAX_BODY)
        .map_err(FetchError::Net)?;
    api::parse_forecast(&bytes, place, now()).map_err(FetchError::Api)
}

fn fetch_search(
    t: &dyn Transport,
    now: &dyn Fn() -> i64,
    query: &str,
) -> Result<Vec<Place>, FetchError> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    if !clock_is_set(now()) {
        return Err(FetchError::Net(NetError::ClockNotSet));
    }
    let bytes = t
        .get(&api::geocode_url(query), MAX_GEO_BODY)
        .map_err(FetchError::Net)?;
    api::parse_geocode(&bytes).map_err(FetchError::Api)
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
            state: Mutex::new(State::default()),
        }
    }

    /// A worker with the real transport and system clock.
    pub fn system() -> Worker {
        Worker::new(Arc::new(UreqTransport::new()), Arc::new(system_unix))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Start a job. False if it was not started: a forecast for that place is already in
    /// flight. A new search supersedes any older one (its result will be dropped).
    pub fn request(&self, job: Job) -> bool {
        match job {
            Job::Forecast(p) => self.start_forecast(p),
            Job::Search(q) => self.start_search(q),
        }
    }

    fn start_forecast(&self, place: Place) -> bool {
        {
            let mut st = self.state();
            if st.in_flight.iter().any(|q| same_place(q, &place)) {
                return false;
            }
            st.in_flight.push(place.clone());
        }
        let (t, now, tx) = (self.transport.clone(), self.now.clone(), self.tx.clone());
        let p = place.clone();
        self.spawn(
            move || {
                let r = fetch_forecast(t.as_ref(), now.as_ref(), &p);
                let _ = tx.send(Msg::Forecast(p, r));
            },
            || {
                Msg::Forecast(
                    place,
                    Err(FetchError::Net(NetError::Other(
                        "could not start a thread".into(),
                    ))),
                )
            },
        );
        true
    }

    fn start_search(&self, query: String) -> bool {
        let seq = {
            let mut st = self.state();
            st.search_seq += 1;
            st.search_running = true;
            st.search_seq
        };
        let (t, now, tx) = (self.transport.clone(), self.now.clone(), self.tx.clone());
        let q = query.clone();
        self.spawn(
            move || {
                let r = fetch_search(t.as_ref(), now.as_ref(), &q);
                let _ = tx.send(Msg::Search(seq, q, r));
            },
            || {
                Msg::Search(
                    seq,
                    query,
                    Err(FetchError::Net(NetError::Other(
                        "could not start a thread".into(),
                    ))),
                )
            },
        );
        true
    }

    /// Run `work` on a new thread; if no thread can be made, report `failed()` instead.
    fn spawn(&self, work: impl FnOnce() + Send + 'static, failed: impl FnOnce() -> Msg) {
        if std::thread::Builder::new()
            .name("weather-net".into())
            .spawn(work)
            .is_err()
        {
            let _ = self.tx.send(failed());
        }
    }

    /// Finished jobs since the last call; never blocks.
    pub fn poll(&self) -> Vec<Done> {
        let msgs: Vec<Msg> = {
            let rx = self.rx.lock().unwrap_or_else(|e| e.into_inner());
            std::iter::from_fn(|| rx.try_recv().ok()).collect()
        };
        let mut out = Vec::new();
        let mut st = self.state();
        for m in msgs {
            match m {
                Msg::Forecast(p, r) => {
                    st.in_flight.retain(|q| !same_place(q, &p));
                    out.push(Done::Forecast(p, r));
                }
                Msg::Search(seq, q, r) if seq == st.search_seq => {
                    st.search_running = false;
                    out.push(Done::Search(q, r));
                }
                Msg::Search(..) => {}
            }
        }
        out
    }

    /// Whether any forecast request or the current search is still running.
    pub fn busy(&self) -> bool {
        let st = self.state();
        !st.in_flight.is_empty() || st.search_running
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::SANE_UNIX;

    #[test]
    fn classify_clock_and_tls() {
        let kind = ureq::ErrorKind::Io;
        let msg = "invalid peer certificate: NotValidYet";
        assert_eq!(classify_transport(kind, msg, 0), NetError::ClockNotSet);
        assert!(matches!(
            classify_transport(kind, msg, SANE_UNIX + 1),
            NetError::Tls(_)
        ));
        assert!(matches!(
            classify_transport(kind, "invalid peer certificate: UnknownIssuer", 0),
            NetError::Tls(_)
        ));
    }

    #[test]
    fn classify_offline_and_timeout() {
        assert_eq!(
            classify_transport(ureq::ErrorKind::Dns, "dns failed", SANE_UNIX),
            NetError::Offline
        );
        assert_eq!(
            classify_transport(ureq::ErrorKind::ConnectionFailed, "refused", SANE_UNIX),
            NetError::Offline
        );
        assert_eq!(
            classify_transport(ureq::ErrorKind::Io, "timed out reading response", SANE_UNIX),
            NetError::Timeout
        );
        assert!(matches!(
            classify_transport(ureq::ErrorKind::BadStatus, "weird", SANE_UNIX),
            NetError::Other(_)
        ));
    }

    #[test]
    fn bounded_read() {
        assert_eq!(read_bounded(&b"abc"[..], 3).unwrap(), Some(b"abc".to_vec()));
        assert_eq!(read_bounded(&b"abcd"[..], 3).unwrap(), None);
    }
}
