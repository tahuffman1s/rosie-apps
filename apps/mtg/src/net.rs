//! HTTPS transport and the background worker. The UI never blocks: it hands the [`Worker`] a
//! [`Job`] and polls for [`Done`]; fetching, parsing and image decoding run on worker threads.

use std::cell::Cell;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rosie_app::rosie_ui::canvas::GreyImage;

use crate::scryfall::{self, Found, Ruling};

/// Before this (2024-01-01) the clock is taken as not set: certificates cannot be checked.
const CLOCK_SET_AFTER: u64 = 1_704_067_200;
/// Scryfall asks for 50 to 100 ms between API requests.
const API_GAP: Duration = Duration::from_millis(120);
/// Card pictures kept on the device.
const MAX_IMAGES: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    /// No route, DNS failure or refused connection.
    Offline,
    ClockNotSet,
    Timeout,
    Http {
        status: u16,
        details: Option<String>,
    },
    TooLarge,
    Tls,
    /// The answer could not be read.
    Bad,
    Other(String),
}

impl NetError {
    /// A short text for the user.
    pub fn message(&self) -> String {
        match self {
            NetError::Offline => "No connection. Check Wi-Fi.".into(),
            NetError::ClockNotSet => "The device clock is not set, so secure connections fail. Set the date and time in Settings.".into(),
            NetError::Timeout => "Scryfall did not answer in time.".into(),
            NetError::Http { status: 429, .. } => "Scryfall refused the request (too many requests). Try again in a minute.".into(),
            NetError::Http { status, .. } if *status >= 500 => format!("Scryfall is having trouble (error {status}). Try again later."),
            NetError::Http { status, details: Some(d) } => format!("Scryfall refused the request (error {status}): {d}"),
            NetError::Http { status, .. } => format!("Scryfall refused the request (error {status})."),
            NetError::TooLarge => "Scryfall sent more data than expected.".into(),
            NetError::Tls => "The secure connection to Scryfall failed. Check the date and time in Settings.".into(),
            NetError::Bad => "Scryfall's answer could not be read.".into(),
            NetError::Other(_) => "The request failed.".into(),
        }
    }
}

/// Fetches a URL's body, at most `max_bytes` of it.
pub trait Transport: Send + Sync {
    fn get(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, NetError>;
}

/// The real transport: ureq with rustls.
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl Default for UreqTransport {
    fn default() -> Self {
        let agent = ureq::AgentBuilder::new()
            .user_agent(concat!(
                "rosie-mtg/",
                env!("CARGO_PKG_VERSION"),
                " (+https://github.com/tahuffman1s/rosie-apps)"
            ))
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(20))
            .timeout(Duration::from_secs(45))
            .build();
        UreqTransport { agent }
    }
}

fn read_bounded(r: impl Read, max: usize) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    r.take(max as u64 + 1).read_to_end(&mut v).ok()?;
    (v.len() <= max).then_some(v)
}

fn classify(kind: ureq::ErrorKind, text: &str) -> NetError {
    let l = text.to_ascii_lowercase();
    if ["certificate", "tls", "handshake", "notvalidyet", "expired"]
        .iter()
        .any(|k| l.contains(k))
    {
        NetError::Tls
    } else if l.contains("timed out") || l.contains("timeout") || l.contains("would block") {
        NetError::Timeout
    } else if matches!(
        kind,
        ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed
    ) {
        NetError::Offline
    } else {
        NetError::Other(text.to_string())
    }
}

impl Transport for UreqTransport {
    fn get(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, NetError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if now < CLOCK_SET_AFTER {
            return Err(NetError::ClockNotSet);
        }
        // Scryfall requires both headers on API requests.
        match self
            .agent
            .get(url)
            .set("Accept", "application/json;q=0.9,*/*;q=0.8")
            .call()
        {
            Ok(resp) => read_bounded(resp.into_reader(), max_bytes).ok_or(NetError::TooLarge),
            Err(ureq::Error::Status(status, resp)) => {
                let details = read_bounded(resp.into_reader(), 16 << 10)
                    .and_then(|b| scryfall::parse_error(&b));
                Err(NetError::Http { status, details })
            }
            Err(ureq::Error::Transport(t)) => Err(classify(t.kind(), &t.to_string())),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Search(String),
    /// The card with this Scryfall id.
    Card(String),
    /// Rulings of the card with this id.
    Rulings(String),
    /// A card picture: read `file` if it is there, else fetch `url` and keep it in `file`.
    Image {
        url: String,
        file: PathBuf,
    },
    /// Pictures of mana symbols ("W", "2/U", "T"), kept as SVG files in `dir`.
    Symbols {
        syms: Vec<String>,
        dir: PathBuf,
    },
}

#[derive(Debug)]
pub enum Done {
    Search(String, Result<Found, NetError>),
    Card(String, Result<Box<scryfall::Card>, NetError>),
    Rulings(String, Result<Vec<Ruling>, NetError>),
    Image(String, Result<GreyImage, NetError>),
    /// The symbols that could be had.
    Symbols(Vec<(String, GreyImage)>),
}

/// Runs jobs on background threads. Used from the UI thread only; cheap to poll.
pub struct Worker {
    transport: Arc<dyn Transport>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    pending: Cell<usize>,
    /// When the last API request was started.
    gate: Arc<Mutex<Option<Instant>>>,
}

fn api_get(
    t: &dyn Transport,
    gate: &Mutex<Option<Instant>>,
    url: &str,
    max: usize,
) -> Result<Vec<u8>, NetError> {
    {
        let mut last = gate.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(wait) = last.and_then(|l| API_GAP.checked_sub(l.elapsed())) {
            std::thread::sleep(wait);
        }
        *last = Some(Instant::now());
    }
    t.get(url, max)
}

fn search(t: &dyn Transport, gate: &Mutex<Option<Instant>>, q: &str) -> Result<Found, NetError> {
    match api_get(t, gate, &scryfall::search_url(q), scryfall::MAX_SEARCH_BODY) {
        Ok(b) => scryfall::parse_search(&b, q).ok_or(NetError::Bad),
        // Scryfall answers a search without matches with 404.
        Err(NetError::Http { status: 404, .. }) => Ok(Found::default()),
        Err(e) => Err(e),
    }
}

fn rulings(
    t: &dyn Transport,
    gate: &Mutex<Option<Instant>>,
    id: &str,
) -> Result<Vec<Ruling>, NetError> {
    let url = scryfall::rulings_url(id).ok_or(NetError::Bad)?;
    let b = api_get(t, gate, &url, scryfall::MAX_RULINGS_BODY)?;
    scryfall::parse_rulings(&b).ok_or(NetError::Bad)
}

/// A JPEG as a grey image.
pub fn decode_jpeg(bytes: &[u8]) -> Option<GreyImage> {
    let mut d = jpeg_decoder::Decoder::new(bytes);
    let px = d.decode().ok()?;
    let info = d.info()?;
    let (w, h) = (info.width as u32, info.height as u32);
    let n = w as usize * h as usize;
    let pixels: Vec<u8> = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => px,
        jpeg_decoder::PixelFormat::RGB24 => px
            .chunks_exact(3)
            .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
            .collect(),
        _ => return None,
    };
    (n > 0 && pixels.len() == n).then_some(GreyImage {
        width: w,
        height: h,
        pixels,
    })
}

/// Keep the newest `keep` files of `dir`.
fn prune(dir: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort();
    let extra = files.len().saturating_sub(keep);
    for (_, p) in files.into_iter().take(extra) {
        let _ = std::fs::remove_file(p);
    }
}

fn picture(t: &dyn Transport, url: &str, file: &Path) -> Result<GreyImage, NetError> {
    if let Some(img) = std::fs::read(file).ok().and_then(|b| decode_jpeg(&b)) {
        return Ok(img);
    }
    if !url.starts_with("https://") {
        return Err(NetError::Bad);
    }
    let bytes = t.get(url, scryfall::MAX_IMAGE_BODY)?;
    let img = decode_jpeg(&bytes).ok_or(NetError::Bad)?;
    crate::game::write_atomic(file, &bytes);
    if let Some(dir) = file.parent() {
        prune(dir, MAX_IMAGES);
    }
    Ok(img)
}

/// Pixels a symbol is rasterised at (drawn smaller).
const SYMBOL_PX: u32 = 96;

fn symbol(t: &dyn Transport, sym: &str, dir: &Path) -> Option<GreyImage> {
    let url = scryfall::symbol_url(sym)?;
    let file = dir.join(url.rsplit('/').next()?);
    let render = |b: &[u8]| rosie_app::rosie_ui::svg::render_grey(b, SYMBOL_PX);
    if let Some(img) = std::fs::read(&file).ok().and_then(|b| render(&b)) {
        return Some(img);
    }
    let bytes = t.get(&url, scryfall::MAX_SYMBOL_BODY).ok()?;
    let img = render(&bytes)?;
    crate::game::write_atomic(&file, &bytes);
    Some(img)
}

impl Worker {
    pub fn new(transport: Arc<dyn Transport>) -> Worker {
        let (tx, rx) = channel();
        Worker {
            transport,
            tx,
            rx,
            pending: Cell::new(0),
            gate: Arc::new(Mutex::new(None)),
        }
    }

    pub fn system() -> Worker {
        Worker::new(Arc::new(UreqTransport::default()))
    }

    pub fn request(&self, job: Job) {
        let (t, tx, gate) = (self.transport.clone(), self.tx.clone(), self.gate.clone());
        let failed = match &job {
            Job::Search(q) => Done::Search(q.clone(), Err(NetError::Other("no thread".into()))),
            Job::Rulings(id) => Done::Rulings(id.clone(), Err(NetError::Other("no thread".into()))),
            Job::Card(id) => Done::Card(id.clone(), Err(NetError::Other("no thread".into()))),
            Job::Image { url, .. } => {
                Done::Image(url.clone(), Err(NetError::Other("no thread".into())))
            }
            Job::Symbols { .. } => Done::Symbols(Vec::new()),
        };
        self.pending.set(self.pending.get() + 1);
        let work = move || {
            let done = match job {
                Job::Search(q) => {
                    let r = search(t.as_ref(), &gate, &q);
                    Done::Search(q, r)
                }
                Job::Card(id) => {
                    let r = match scryfall::card_url(&id) {
                        Some(url) => api_get(t.as_ref(), &gate, &url, scryfall::MAX_RULINGS_BODY)
                            .and_then(|b| {
                                scryfall::parse_card(&b).map(Box::new).ok_or(NetError::Bad)
                            }),
                        None => Err(NetError::Bad),
                    };
                    Done::Card(id, r)
                }
                Job::Rulings(id) => {
                    let r = rulings(t.as_ref(), &gate, &id);
                    Done::Rulings(id, r)
                }
                Job::Image { url, file } => {
                    let r = picture(t.as_ref(), &url, &file);
                    Done::Image(url, r)
                }
                Job::Symbols { syms, dir } => Done::Symbols(
                    syms.into_iter()
                        .filter_map(|s| symbol(t.as_ref(), &s, &dir).map(|i| (s, i)))
                        .collect(),
                ),
            };
            let _ = tx.send(done);
        };
        if std::thread::Builder::new()
            .name("mtg-net".into())
            .spawn(work)
            .is_err()
        {
            let _ = self.tx.send(failed);
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.get() > 0
    }

    /// Finished jobs. With `wait`, blocks up to that long for the first one while jobs run.
    pub fn poll(&self, wait: Option<Duration>) -> Vec<Done> {
        let mut out = Vec::new();
        if let (Some(w), true) = (wait, self.busy()) {
            out.extend(self.rx.recv_timeout(w).ok());
        }
        out.extend(self.rx.try_iter());
        self.pending
            .set(self.pending.get().saturating_sub(out.len()));
        out
    }
}
