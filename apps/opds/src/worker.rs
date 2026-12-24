//! The background worker. The UI never blocks: it hands the [`Worker`] a [`Job`] and polls
//! for [`Done`]; fetching, parsing, picture decoding and downloads run on worker threads.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use rosie_app::rosie_ui::canvas::GreyImage;

use crate::net::{
    auth_for, Auth, NetError, Request, Transport, UreqTransport, MAX_COVER, MAX_FEED,
};
use crate::opds::{self, Feed, Format, Search};
use crate::store;

/// Covers are scaled down to this width before they are kept in memory.
const COVER_W: u32 = 420;

/// A catalog address and the login that goes to it (and only to it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Login {
    pub catalog: String,
    pub auth: Option<Auth>,
}

impl Login {
    fn request(&self, url: &str) -> Request {
        // Adding a catalog: there is no catalog yet, the address tried is it.
        let catalog = if self.catalog.is_empty() {
            url
        } else {
            &self.catalog
        };
        Request::new(url, auth_for(url, catalog, &self.auth))
    }
}

/// How far a download is; shared with its thread.
#[derive(Debug, Default)]
pub struct Progress {
    got: AtomicU64,
    /// 0: not known.
    total: AtomicU64,
    cancel: AtomicBool,
}

impl Progress {
    pub fn got(&self) -> u64 {
        self.got.load(Ordering::Relaxed)
    }

    pub fn total(&self) -> Option<u64> {
        Some(self.total.load(Ordering::Relaxed)).filter(|t| *t > 0)
    }

    pub fn set(&self, got: u64, total: Option<u64>) {
        self.got.store(got, Ordering::Relaxed);
        self.total.store(total.unwrap_or(0), Ordering::Relaxed);
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// "1.2 MB of 3.4 MB"
    pub fn text(&self) -> String {
        match self.total() {
            Some(t) => format!(
                "{} of {}",
                store::size_text(self.got()),
                store::size_text(t)
            ),
            None => store::size_text(self.got()),
        }
    }

    pub fn fraction(&self) -> f32 {
        self.total()
            .map_or(0.0, |t| (self.got() as f32 / t as f32).clamp(0.0, 1.0))
    }
}

#[derive(Debug)]
pub enum Job {
    /// Open a catalog document: the first of `urls` that is one.
    Feed {
        tag: u64,
        urls: Vec<String>,
        login: Login,
    },
    /// Search a catalog.
    Search {
        tag: u64,
        search: Search,
        terms: String,
        login: Login,
    },
    Cover {
        url: String,
        login: Login,
    },
    /// Download a book into `dir` as `stem.<format>`.
    Download {
        tag: u64,
        url: String,
        login: Login,
        dir: PathBuf,
        stem: String,
        format: Format,
        progress: Arc<Progress>,
    },
}

/// A catalog document and the address it came from (after redirects).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub url: String,
    pub feed: Feed,
}

#[derive(Debug)]
pub enum Done {
    Feed(u64, Result<Opened, NetError>),
    Cover(String, Option<GreyImage>),
    Download(u64, Result<PathBuf, NetError>),
}

pub fn fetch_feed(t: &dyn Transport, url: &str, login: &Login) -> Result<Opened, NetError> {
    let resp = t.get(&login.request(url), MAX_FEED)?;
    let feed = opds::parse(&resp.text(), &resp.url).map_err(|_| NetError::NotCatalog)?;
    Ok(Opened {
        url: resp.url,
        feed,
    })
}

fn first_feed(t: &dyn Transport, urls: &[String], login: &Login) -> Result<Opened, NetError> {
    let mut first = None;
    for u in urls {
        match fetch_feed(t, u, login) {
            Ok(o) => return Ok(o),
            // The server is there and wants a login: another address will not help.
            Err(NetError::Login) => return Err(NetError::Login),
            Err(e) => first = first.or(Some(e)),
        }
    }
    Err(first.unwrap_or(NetError::NotCatalog))
}

pub fn search(
    t: &dyn Transport,
    search: &Search,
    terms: &str,
    login: &Login,
) -> Result<Opened, NetError> {
    let template = match search {
        Search::Template(t) => t.clone(),
        Search::Description(url) => {
            let resp = t.get(&login.request(url), MAX_FEED)?;
            opds::opensearch_template(&resp.text(), &resp.url).ok_or(NetError::NotCatalog)?
        }
    };
    let url = opds::search_url(&template, terms).ok_or(NetError::NotCatalog)?;
    fetch_feed(t, &url, login)
}

/// Shrink a grey picture to at most `max_w` wide by averaging.
fn shrink(img: GreyImage, max_w: u32) -> GreyImage {
    if img.width <= max_w || img.height == 0 {
        return img;
    }
    let (w, h) = (
        max_w,
        ((img.height as u64 * max_w as u64) / img.width as u64).max(1) as u32,
    );
    let mut out = vec![0u8; (w * h) as usize];
    for y in 0..h {
        let (y0, y1) = (
            (y as u64 * img.height as u64 / h as u64) as u32,
            (((y + 1) as u64 * img.height as u64).div_ceil(h as u64) as u32).min(img.height),
        );
        for x in 0..w {
            let (x0, x1) = (
                (x as u64 * img.width as u64 / w as u64) as u32,
                (((x + 1) as u64 * img.width as u64).div_ceil(w as u64) as u32).min(img.width),
            );
            let (mut sum, mut n) = (0u32, 0u32);
            for yy in y0..y1.max(y0 + 1).min(img.height) {
                let row = &img.pixels[(yy * img.width) as usize..];
                for xx in x0..x1.max(x0 + 1).min(img.width) {
                    sum += row[xx as usize] as u32;
                    n += 1;
                }
            }
            out[(y * w + x) as usize] = (sum / n.max(1)) as u8;
        }
    }
    GreyImage {
        width: w,
        height: h,
        pixels: out,
    }
}

fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000) as u8
}

fn decode_jpeg(bytes: &[u8]) -> Option<GreyImage> {
    let mut d = jpeg_decoder::Decoder::new(bytes);
    d.read_info().ok()?;
    // Decode at a reduced size when the picture is large (the decoder halves as needed).
    let _ = d.scale(COVER_W as u16, (COVER_W * 2) as u16);
    let px = d.decode().ok()?;
    let info = d.info()?;
    let (w, h) = (info.width as u32, info.height as u32);
    let pixels: Vec<u8> = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => px,
        jpeg_decoder::PixelFormat::RGB24 => {
            px.chunks_exact(3).map(|p| luma(p[0], p[1], p[2])).collect()
        }
        _ => return None,
    };
    (w > 0 && h > 0 && pixels.len() == (w * h) as usize).then_some(GreyImage {
        width: w,
        height: h,
        pixels,
    })
}

fn decode_png(bytes: &[u8]) -> Option<GreyImage> {
    let mut d =
        png::Decoder::new_with_limits(std::io::Cursor::new(bytes), png::Limits { bytes: 96 << 20 });
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0u8; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let data = &buf[..info.buffer_size()];
    // Transparent pixels are drawn on white paper.
    let over = |v: u8, a: u8| ((v as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8;
    let pixels: Vec<u8> = match info.color_type {
        png::ColorType::Grayscale => data.to_vec(),
        png::ColorType::GrayscaleAlpha => data.chunks_exact(2).map(|p| over(p[0], p[1])).collect(),
        png::ColorType::Rgb => data
            .chunks_exact(3)
            .map(|p| luma(p[0], p[1], p[2]))
            .collect(),
        png::ColorType::Rgba => data
            .chunks_exact(4)
            .map(|p| over(luma(p[0], p[1], p[2]), p[3]))
            .collect(),
        png::ColorType::Indexed => return None,
    };
    (w > 0 && h > 0 && pixels.len() == w as usize * h as usize).then_some(GreyImage {
        width: w,
        height: h,
        pixels,
    })
}

/// A JPEG or PNG as a grey picture no wider than a cover is shown.
pub fn decode_picture(bytes: &[u8]) -> Option<GreyImage> {
    let img = if bytes.starts_with(&[0xff, 0xd8]) {
        decode_jpeg(bytes)
    } else if bytes.starts_with(b"\x89PNG") {
        decode_png(bytes)
    } else {
        None
    }?;
    Some(shrink(img, COVER_W))
}

/// Whether a file's first bytes are a web page (a login or error page saved as a book).
fn looks_like_html(head: &[u8]) -> bool {
    let s = String::from_utf8_lossy(head)
        .trim_start_matches('\u{feff}')
        .trim_start()
        .to_ascii_lowercase();
    s.starts_with("<!doctype html") || s.starts_with("<html")
}

#[allow(clippy::too_many_arguments)]
pub fn download(
    t: &dyn Transport,
    url: &str,
    login: &Login,
    dir: &Path,
    stem: &str,
    format: Format,
    progress: &Progress,
) -> Result<PathBuf, NetError> {
    let disk = |e: std::io::Error| NetError::Disk(e.to_string());
    std::fs::create_dir_all(dir).map_err(disk)?;
    let part = dir.join(format!(".{:016x}.part", crate::text::fnv64(url)));
    let fetched = (|| {
        let mut f = std::fs::File::create(&part).map_err(disk)?;
        let head = t.download(&login.request(url), &mut f, &mut |got, total| {
            progress.set(got, total);
            !progress.cancel.load(Ordering::Relaxed)
        })?;
        f.sync_all().map_err(disk)?;
        drop(f);
        let mut first = [0u8; 256];
        let n = std::fs::File::open(&part)
            .and_then(|mut f| std::io::Read::read(&mut f, &mut first))
            .map_err(disk)?;
        if n == 0 || head.content_type.starts_with("text/html") || looks_like_html(&first[..n]) {
            return Err(NetError::NotBook);
        }
        let path = store::free_path(dir, stem, format.ext());
        std::fs::rename(&part, &path).map_err(disk)?;
        Ok(path)
    })();
    if fetched.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    fetched
}

/// Runs jobs on background threads. Used from the UI thread only; cheap to poll.
pub struct Worker {
    transport: Arc<dyn Transport>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    pending: Cell<usize>,
}

impl Worker {
    pub fn new(transport: Arc<dyn Transport>) -> Worker {
        let (tx, rx) = channel();
        Worker {
            transport,
            tx,
            rx,
            pending: Cell::new(0),
        }
    }

    pub fn system() -> Worker {
        Worker::new(Arc::new(UreqTransport::default()))
    }

    pub fn request(&self, job: Job) {
        let (t, tx) = (self.transport.clone(), self.tx.clone());
        let no_thread = || NetError::Other("no thread".into());
        let failed = match &job {
            Job::Feed { tag, .. } | Job::Search { tag, .. } => Done::Feed(*tag, Err(no_thread())),
            Job::Cover { url, .. } => Done::Cover(url.clone(), None),
            Job::Download { tag, .. } => Done::Download(*tag, Err(no_thread())),
        };
        self.pending.set(self.pending.get() + 1);
        let work = move || {
            let t = t.as_ref();
            let done = match job {
                Job::Feed { tag, urls, login } => Done::Feed(tag, first_feed(t, &urls, &login)),
                Job::Search {
                    tag,
                    search: s,
                    terms,
                    login,
                } => Done::Feed(tag, search(t, &s, &terms, &login)),
                Job::Cover { url, login } => {
                    let img = t
                        .get(&login.request(&url), MAX_COVER)
                        .ok()
                        .and_then(|r| decode_picture(&r.body));
                    Done::Cover(url, img)
                }
                Job::Download {
                    tag,
                    url,
                    login,
                    dir,
                    stem,
                    format,
                    progress,
                } => Done::Download(
                    tag,
                    download(t, &url, &login, &dir, &stem, format, &progress),
                ),
            };
            let _ = tx.send(done);
        };
        if std::thread::Builder::new()
            .name("opds-net".into())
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
