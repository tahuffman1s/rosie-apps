//! Demo scenes for screenshots and tests: `WIKI_DEMO=<scene>` builds the app on a made-up
//! wiki and a fixture transport (the catalogue from `tests/fixtures`, no network).
//!
//! Scenes: home, empty, search, results, article, article-2, table, contents, text, library,
//! book, delete, places, folder, sd (downloads go to the card), sd-exfat (a card without the 4 GB limit), catalog, languages, projects, edition, edition-small (the one the fixture
//! transport has the file of), downloading, paused, offline.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rosie_app::AppEnv;

use super::{Dl, Load, Screen, Tab, WikiApp};
use crate::catalog;
use crate::net::{NetError, Response, Transport};
use crate::store::{self, Visit};
use crate::worker::{self, Progress, Worker};
use crate::zimw::Writer;

/// The file name of the made-up wiki.
pub const DEMO_FILE: &str = "coast_en_all_2026-11.zim";
/// The edition of the fixture catalogue the fixture transport has a file for.
pub const SMALL_URL: &str =
    "https://lb.download.kiwix.org/zim/wikipedia/wikipedia_en_knots_maxi_2026-10.zim";

/// The fixture directory baked in at build time.
pub fn fixture_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"))
}

/// A grey picture of sea, sky and a tower, as a PNG.
pub fn demo_png(w: u32, h: u32) -> Vec<u8> {
    let mut px = vec![0u8; (w * h) as usize];
    let horizon = h * 62 / 100;
    for y in 0..h {
        for x in 0..w {
            let mut v = if y < horizon {
                236 - (y * 50 / horizon) as i32
            } else {
                120 - ((y - horizon) * 50 / (h - horizon)) as i32
                    + if (y / 3 + x / 9) % 5 == 0 { 26 } else { 0 }
            };
            // The tower: a tapering column with a dark lantern on top.
            let (cx, top, base) = (
                w as i32 * 2 / 3,
                h as i32 / 6,
                horizon as i32 + h as i32 / 12,
            );
            let (xi, yi) = (x as i32, y as i32);
            if yi >= top && yi < base {
                let half = 6 + (yi - top) * (w as i32 / 22) / (base - top);
                if (xi - cx).abs() <= half {
                    v = if yi < top + h as i32 / 14 {
                        40
                    } else if ((yi - top) / (h as i32 / 9)) % 2 == 0 {
                        250
                    } else {
                        90
                    };
                }
            }
            px[(y * w + x) as usize] = v.clamp(0, 255) as u8;
        }
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(Cursor::new(&mut out), w, h);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    if let Ok(mut wr) = enc.write_header() {
        let _ = wr.write_image_data(&px);
    }
    out
}

const LIGHTHOUSE: &str = r##"<html><head><title>Lighthouse</title></head><body>
<h1 id="firstHeading">Lighthouse</h1>
<div class="hatnote">For the lamp room at the top of the tower, see <a href="Lantern_room">Lantern room</a>.</div>
<table class="infobox"><caption>Skerry Point Light</caption>
<tr><td colspan="2"><img src="../I/skerry.png" width="300" height="200"></td></tr>
<tr><th>Built</th><td>1861</td></tr>
<tr><th>Height</th><td>34 m (112 ft)</td></tr>
<tr><th>Range</th><td>21 nautical miles</td></tr>
<tr><th>Signal</th><td>Two white flashes every 15 s</td></tr>
</table>
<p>A <b>lighthouse</b> is a tower built to send out light as an aid to <a href="Navigation">navigation</a> at sea. Lighthouses mark dangerous coasts, shoals and reefs, and the safe way into a <a href="Harbour">harbour</a>. Each one shows its own pattern of flashes, its <i>character</i>, so that a sailor who sees it knows which light it is.<sup class="reference"><a href="#cite_note-1">[1]</a></sup></p>
<p>The light itself is weak by modern standards. What carries it to the horizon is the <a href="Fresnel_lens">Fresnel lens</a>, which gathers the lamp's light into a flat beam, and the height of the tower, which lifts the beam over the curve of the <a href="Tide">sea</a>.</p>
<h2 id="History">History</h2>
<p>The earliest lights were fires kept on hilltops and later on platforms. Towers followed where the ground was low. With stone towers on wave-swept rocks in the eighteenth century, building them became a craft of its own: stones were cut to lock into each other like the pieces of a puzzle, so that the tower stood as one block.</p>
<figure><img src="../I/skerry.png" width="600" height="400"><figcaption>The tower on Skerry Point, seen from the south at low water</figcaption></figure>
<p>Oil lamps with hollow wicks replaced candles and coal, and from the 1820s lenses replaced mirrors. Keepers lived at the station, trimmed the wicks, wound the clockwork that turned the lens and kept a log of the weather.</p>
<h3 id="Automation">Automation</h3>
<p>Electric lamps and timers made the keeper's nightly work unnecessary. Most stations were automated in the second half of the twentieth century; many of the houses are now let to visitors.</p>
<h2 id="Characteristics">Characteristics</h2>
<p>Charts describe a light in a short code:</p>
<ul><li><b>Fl</b>: flashing, dark longer than light</li><li><b>Oc</b>: occulting, light longer than dark</li><li><b>Iso</b>: equal light and dark<ul><li>the period follows in seconds</li></ul></li></ul>
<table class="wikitable"><caption>Some lights of the coast</caption>
<tr><th>Light</th><th>Built</th><th>Height</th><th>Character</th></tr>
<tr><td><a href="Lighthouse">Skerry Point</a></td><td>1861</td><td>34 m</td><td>Fl(2) W 15s</td></tr>
<tr><td>Marram Head</td><td>1838</td><td>19 m</td><td>Oc W 8s</td></tr>
<tr><td>The Shambles</td><td>1904</td><td>41 m</td><td>Fl W 5s</td></tr>
<tr><td>Outer Bar</td><td>1877</td><td>12 m</td><td>Iso R 4s</td></tr>
</table>
<blockquote><p>A light that is not where the chart says, or does not show what the chart says, is worse than no light.</p></blockquote>
<h2 id="See_also">See also</h2>
<ul><li><a href="Fresnel_lens">Fresnel lens</a></li><li><a href="Tide">Tide</a></li><li><a href="Foghorn">Foghorn</a></li></ul>
<h2 id="References">References</h2>
<ol class="references"><li id="cite_note-1">A made-up source.</li></ol>
</body></html>"##;

const FRESNEL: &str = r##"<html><body><h1>Fresnel lens</h1>
<p>A <b>Fresnel lens</b> is a lens cut into rings. Each ring bends light as the matching part of a thick lens would, but the glass between them is left out, so a lens a metre across weighs a fraction of a solid one. It was first fitted in a <a href="Lighthouse#History">lighthouse</a> in the 1820s.</p>
<h2 id="Orders">Orders</h2>
<p>Lighthouse lenses are sorted into <i>orders</i> by their focal length; the first order is the largest.</p>
<table class="wikitable"><tr><th>Order</th><th>Focal length</th><th>Use</th></tr>
<tr><td>First</td><td>920 mm</td><td>Great sea lights</td></tr>
<tr><td>Third</td><td>500 mm</td><td>Coast and bay lights</td></tr>
<tr><td>Sixth</td><td>150 mm</td><td>Harbour and pier lights</td></tr></table>
<p>The power of a lens of focal length <span class="mwe-math-element"><img src="../I/missing.svg" class="mwe-math-fallback-image-inline" alt="f"></span> grows with the area that catches the light.</p>
</body></html>"##;

const TIDE: &str = r##"<html><body><h1>Tide</h1>
<p>The <b>tide</b> is the regular rise and fall of the sea, caused by the pull of the Moon and the Sun on the turning Earth. On most coasts there are two high waters and two low waters in a little under 25 hours.</p>
<h2 id="Springs_and_neaps">Springs and neaps</h2>
<p>At new and full moon the two pulls work together and the range is greatest: <i>spring tides</i>. At the quarters they work against each other: <i>neap tides</i>. A <a href="Harbour">harbour</a> that dries at low water springs may keep a metre at neaps.</p>
<pre>HW  04:12  4.8 m
LW  10:31  0.7 m
HW  16:40  4.6 m</pre>
</body></html>"##;

const HARBOUR: &str = r##"<html><body><h1>Harbour</h1>
<p>A <b>harbour</b> is a sheltered body of water where ships can lie safely. Its entrance is often marked by a <a href="Lighthouse">lighthouse</a> or by a pair of leading lights, and the depth over its bar changes with the <a href="Tide">tide</a>.</p>
</body></html>"##;

const MAIN: &str = r##"<html><body><h1>Coast Wiki</h1>
<p>A small made-up wiki about the coast, shipped with the Wiki app to try it out.</p>
<ul><li><a href="Lighthouse">Lighthouse</a></li><li><a href="Fresnel_lens">Fresnel lens</a></li><li><a href="Tide">Tide</a></li><li><a href="Harbour">Harbour</a></li></ul>
</body></html>"##;

/// The made-up wiki.
pub fn demo_writer() -> Writer {
    let mut w = Writer::new();
    w.meta("Title", "Coast Wiki")
        .meta(
            "Description",
            "A small made-up wiki about lights, tides and harbours",
        )
        .meta("Language", "eng")
        .meta("Date", "2026-11-20")
        .meta("Name", "coast_en_all")
        .meta("Counter", "text/html=24;image/png=1");
    w.article("Main_Page", "Coast Wiki", MAIN)
        .article("Lighthouse", "Lighthouse", LIGHTHOUSE)
        .article("Fresnel_lens", "Fresnel lens", FRESNEL)
        .article("Tide", "Tide", TIDE)
        .article("Harbour", "Harbour", HARBOUR)
        .redirect("Lighthouses", "Lighthouses", "Lighthouse")
        .file("I/skerry.png", "image/png", &demo_png(600, 400))
        .main_page("Main_Page");
    // Titles to search among.
    for t in [
        "Lantern room",
        "Leading lights",
        "Lifeboat",
        "Light characteristic",
        "Lightship",
        "Limpet",
        "Longshore drift",
        "Lugger",
        "Foghorn",
        "Navigation",
        "Buoy",
        "Breakwater",
        "Sea mark",
        "Pilot boat",
        "Quay",
        "Reef",
        "Shoal",
        "Spring tide",
        "Neap tide",
    ] {
        let html = format!("<html><body><h1>{t}</h1><p><b>{t}</b> is a short made-up article of the <a href=\"Main_Page\">Coast Wiki</a>. See also <a href=\"Lighthouse\">Lighthouse</a>.</p></body></html>");
        w.article(&t.replace(' ', "_"), t, &html);
    }
    w
}

/// Put the made-up wiki into the wiki folder under `books`.
pub fn seed_wiki(books: &Path) -> PathBuf {
    let dir = books.join(store::SUBDIR);
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(DEMO_FILE);
    demo_writer().write(&path).expect("write the demo wiki");
    path
}

/// Serves the fixture catalogue and one small file; records every URL it was asked for.
pub struct FixtureTransport {
    dir: PathBuf,
    /// The bytes served at [`SMALL_URL`].
    pub file: Vec<u8>,
    /// The checksum file served beside it; `None` answers 404.
    pub sha: Option<String>,
    fail: Option<NetError>,
    /// The download breaks off after this many bytes of a response.
    pub cut: Option<usize>,
    /// Ignore `Range` and send the whole file.
    pub no_range: bool,
    /// The address of the list answers 502; Kiwix's own mirror has the file.
    pub lb_down: bool,
    calls: Arc<Mutex<Vec<String>>>,
}

impl FixtureTransport {
    pub fn new(dir: PathBuf) -> FixtureTransport {
        let file = demo_writer().bytes();
        let sha = Some(format!(
            "{}  wikipedia_en_knots_maxi_2026-10.zim\n",
            sha_hex(&file)
        ));
        FixtureTransport {
            dir,
            file,
            sha,
            fail: None,
            cut: None,
            no_range: false,
            lb_down: false,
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
    fn note(&self, url: &str) -> Result<(), NetError> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(url.to_string());
        self.fail.clone().map_or(Ok(()), Err)
    }
}

pub fn sha_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A reader that fails after `left` bytes, like a connection that drops.
struct Cut {
    inner: Cursor<Vec<u8>>,
    left: usize,
}

impl std::io::Read for Cut {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionReset,
                "connection reset",
            ));
        }
        let n = buf.len().min(self.left).min(4096);
        let n = self.inner.read(&mut buf[..n])?;
        self.left -= n;
        Ok(n)
    }
}

impl Transport for FixtureTransport {
    fn get(&self, url: &str, _max: usize) -> Result<Vec<u8>, NetError> {
        self.note(url)?;
        if url == catalog::languages_url() {
            return std::fs::read(self.dir.join("languages.xml")).map_err(|_| NetError::Http(404));
        }
        if url == format!("{SMALL_URL}.sha256") {
            return self
                .sha
                .clone()
                .map(String::into_bytes)
                .ok_or(NetError::Http(404));
        }
        if url.starts_with(&format!("{}/catalog/v2/entries?", catalog::HOST)) {
            if !url.contains("lang=eng&category=wikipedia&") {
                return Ok(EMPTY_FEED.as_bytes().to_vec());
            }
            if !url.ends_with("start=0") {
                return Ok(EMPTY_FEED.as_bytes().to_vec());
            }
            let feed = std::fs::read_to_string(self.dir.join("entries.xml"))
                .map_err(|_| NetError::Http(404))?;
            // The list tells the size of the file this transport really serves.
            let mark = format!("{SMALL_URL}.meta4\" length=\"");
            let feed = match feed.find(&mark) {
                Some(at) => {
                    let from = at + mark.len();
                    let to = from + feed[from..].find('"').unwrap_or(0);
                    format!("{}{}{}", &feed[..from], self.file.len(), &feed[to..])
                }
                None => feed,
            };
            return Ok(feed.into_bytes());
        }
        Err(NetError::Http(404))
    }

    fn pause(&self) {}

    fn open(&self, url: &str, from: u64) -> Result<Response, NetError> {
        self.note(&if from > 0 {
            format!("{url} from {from}")
        } else {
            url.to_string()
        })?;
        let mirror = worker::sources(SMALL_URL).pop().unwrap_or_default();
        if self.lb_down && url == SMALL_URL {
            return Err(NetError::Http(502));
        }
        if url != SMALL_URL && url != mirror {
            return Err(NetError::Http(404));
        }
        let total = self.file.len() as u64;
        let (status, start) = match from {
            0 => (200, 0),
            _ if self.no_range => (200, 0),
            f if f >= total => {
                return Ok(Response {
                    status: 416,
                    len: Some(0),
                    range_start: None,
                    body: Box::new(std::io::empty()),
                })
            }
            f => (206, f),
        };
        let body = self.file[start as usize..].to_vec();
        let len = Some(body.len() as u64);
        let left = self.cut.unwrap_or(usize::MAX);
        Ok(Response {
            status,
            len,
            range_start: (status == 206).then_some(start),
            body: Box::new(Cut {
                inner: Cursor::new(body),
                left,
            }),
        })
    }
}

const EMPTY_FEED: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<feed xmlns=\"http://www.w3.org/2005/Atom\"><totalResults>0</totalResults><startIndex>0</startIndex><itemsPerPage>0</itemsPerPage></feed>\n";

/// Build the app for a scene (unknown names give the home screen).
pub fn scene(env: &AppEnv, scene: &str) -> WikiApp {
    let _ = std::fs::create_dir_all(&env.data);
    if matches!(scene, "places" | "folder" | "sd" | "sd-exfat") {
        // A card with a few folders on it.
        if let Some(r) = &env.sim_root {
            for d in ["Books", "Comics", "Music", ".Trash"] {
                let _ = std::fs::create_dir_all(r.join("sd").join(d));
            }
        }
    }
    if scene != "empty" {
        seed_wiki(&env.books);
    }
    let mut t = FixtureTransport::new(fixture_dir());
    if scene == "offline" {
        t = t.failing(NetError::Offline);
    }
    let mut worker = Worker::new(Arc::new(t));
    worker.free = Arc::new(|_| 5_300_000_000);
    let mut app = WikiApp::new(env, worker);
    if scene != "empty" {
        for (path, title) in [
            ("Harbour", "Harbour"),
            ("Tide", "Tide"),
            ("Fresnel_lens", "Fresnel lens"),
            ("Lighthouse", "Lighthouse"),
        ] {
            app.history.add(Visit {
                file: DEMO_FILE.into(),
                path: path.into(),
                title: title.into(),
            });
        }
    }
    match scene {
        "search" => app.demo_search("li", true),
        "results" => app.demo_search("l", false),
        "article" | "article-2" | "table" | "contents" | "text" => {
            app.demo_open = Some((
                "Lighthouse".into(),
                match scene {
                    "article-2" => 1,
                    "table" => 2,
                    _ => 0,
                },
            ));
            app.demo_then = match scene {
                "contents" => Some(Screen::Contents),
                "text" => Some(Screen::Text),
                _ => None,
            };
        }
        "library" => app.tab = Tab::Library,
        "places" => {
            let _ = app.handle_demo(super::Msg::OpenPlaces);
        }
        "folder" => {
            let _ = app.handle_demo(super::Msg::OpenPlaces);
            let _ = app.handle_demo(super::Msg::Place(1));
        }
        "sd" | "sd-exfat" => {
            if scene == "sd-exfat" {
                if let Some(r) = &env.sim_root {
                    let _ = std::fs::write(r.join("sd/.exfat"), b"");
                }
            }
            // Downloads go to a wiki folder on the card.
            let _ = app.handle_demo(super::Msg::OpenPlaces);
            let _ = app.handle_demo(super::Msg::Place(1));
            let _ = app.handle_demo(super::Msg::MakeFolder);
        }
        "book" => app.screen = Screen::Book(0),
        "delete" => app.screen = Screen::DeleteBook(0),
        "catalog" | "offline" => app.demo_catalog(Screen::Catalog),
        "languages" => app.demo_catalog(Screen::Languages),
        "projects" => app.demo_catalog(Screen::Projects),
        "edition" => app.demo_catalog(Screen::Edition(1)),
        "edition-small" => app.demo_catalog(Screen::Edition(0)),
        "downloading" | "paused" => {
            let list = catalog::parse_entries(
                &std::fs::read_to_string(fixture_dir().join("entries.xml")).unwrap_or_default(),
            )
            .map(|p| p.0)
            .unwrap_or_default();
            if let Some(e) = list
                .into_iter()
                .find(|e| e.name == "wikipedia_en_medicine" && e.flavour == "nopic")
            {
                let got = e.size * 37 / 100;
                app.tab = Tab::Library;
                if scene == "downloading" {
                    let progress = Arc::new(Progress::default());
                    progress.set(got, e.size);
                    app.dl = Dl::Running {
                        edition: e,
                        tag: 0,
                        progress,
                        shown: got,
                    };
                } else {
                    // A part of the right size on disk, without its bytes.
                    let part = worker::part_path(&app.dir, &e);
                    let _ = std::fs::File::create(&part).and_then(|f| f.set_len(got));
                    app.pending = Some(e);
                }
            }
        }
        _ => {}
    }
    app
}

impl WikiApp {
    pub fn demo_search(&mut self, query: &str, typing: bool) {
        self.query = query.to_string();
        self.q_cursor = query.chars().count();
        self.search();
        self.typing = typing;
        self.screen = Screen::Search;
    }

    /// Show a screen of the catalogue; the list is asked for and arrives with the first tick.
    pub fn demo_catalog(&mut self, screen: Screen) {
        let _ = self.open_catalog();
        self.screen = screen;
        if matches!(screen, Screen::Edition(_)) {
            // The screen needs the list at once.
            let done = self.worker.poll(Some(std::time::Duration::from_secs(30)));
            done.into_iter().for_each(|d| self.take(d));
            let more = self.worker.poll(Some(std::time::Duration::from_secs(30)));
            more.into_iter().for_each(|d| self.take(d));
            if !matches!(self.editions, Load::Ready(_)) {
                self.screen = Screen::Catalog;
            }
        }
    }
}
