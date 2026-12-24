//! The app: state, messages and what each one does. Screens are in `views`, the page of an
//! article in `page` (setting it in type) and `article` (drawing it).

pub mod article;
pub mod demo;
pub mod page;
mod views;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rosie_app::rosie_platform::storage::{self, Medium};
use rosie_app::rosie_platform::Key;
use rosie_app::rosie_ui::gesture::Dir;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::theme::{MARGIN, S, STATUS_H};
use rosie_app::rosie_ui::widget::{El, KeyPress, KeyboardState, PageSink};
use rosie_app::{AppEnv, Ctx, Flow, RosieApp, TypedKey};

use crate::catalog::{self, Edition, Language};
use crate::doc::{target, Target};
use crate::net::NetError;
use crate::store::{self, Book, History, Settings, TextSize, Visit};
use crate::worker::{self, Done, Job, Progress, Worker};
use crate::zim::{Hit, Zim};
use article::{PageView, Pictures, Reading, Shared};
use page::Typo;

const FAST_MS: u64 = 250;
const IDLE_MS: u64 = 1000;
/// Time spent setting the rest of an article per tick.
const LAYOUT_SLICE: Duration = Duration::from_millis(60);
/// Articles kept for Back.
const MAX_TRAIL: usize = 50;
/// Titles looked up for what is typed.
const MAX_HITS: usize = 60;
/// Height of the header of the article screen (a header with a back arrow).
pub const HEADER_H: u32 = 72;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Read,
    Library,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Search,
    Article,
    /// The sections of the article.
    Contents,
    /// Text size and typeface.
    Text,
    /// What can be downloaded.
    Catalog,
    Languages,
    Projects,
    /// One edition of the list.
    Edition(usize),
    /// One file of the library.
    Book(usize),
    DeleteBook(usize),
    /// Where downloads are saved: the storage to pick a folder on.
    Places,
    /// A folder of that storage, to save to or to go further into.
    Folder,
}

/// A storage volume: the reader's own, an SD card, a USB drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    /// "Reader", "SD card", "USB drive".
    pub label: String,
    pub root: PathBuf,
    /// Formatted as FAT32: no file of 4 GB or more.
    pub fat: bool,
}

/// The reader's own storage and what else is mounted (asked anew whenever it is shown: a
/// card may have come or gone). In the sim the card is `<ROSIE_SIM_ROOT>/sd` when it exists.
fn volumes_of(env: &AppEnv) -> Box<dyn Fn() -> Vec<Volume>> {
    let internal = match (&env.sim_root, env.books == Path::new("/mnt/ext1")) {
        (Some(r), true) => r.join("books"),
        _ => env.books.clone(),
    };
    let reader = move |fat: bool| Volume {
        label: "Reader".into(),
        root: internal.clone(),
        fat,
    };
    match env.sim_root.clone() {
        Some(r) => Box::new(move || {
            let mut v = vec![reader(true)];
            let sd = r.join("sd");
            if sd.is_dir() {
                // A card formatted as exFAT, for the demo scenes and tests: one with this file on it.
                let fat = !sd.join(".exfat").exists();
                v.push(Volume {
                    label: "SD card".into(),
                    root: sd,
                    fat,
                });
            }
            v
        }),
        None => Box::new(move || {
            let mounts = storage::mounts();
            let own = reader(true);
            let fat = mounts
                .iter()
                .find(|m| m.path == own.root)
                .is_none_or(|m| !store::large_files(Path::new(&m.device), &m.fstype));
            let mut v = vec![Volume { fat, ..own.clone() }];
            for m in mounts.into_iter().filter(|m| m.path != own.root) {
                let label = match m.medium {
                    Medium::Sd => "SD card",
                    Medium::Usb => "USB drive",
                    _ => "Storage",
                };
                v.push(Volume {
                    label: label.into(),
                    fat: !store::large_files(Path::new(&m.device), &m.fstype),
                    root: m.path,
                });
            }
            v
        }),
    }
}

#[derive(Clone, Debug)]
pub enum Load<T> {
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

pub enum Dl {
    Idle,
    Running {
        edition: Edition,
        tag: u64,
        progress: Arc<Progress>,
        shown: u64,
    },
    Failed(String),
}

/// An article left by following a link, to come back to.
#[derive(Clone, Debug)]
struct Step {
    path: String,
    /// The block the page shown began with.
    block: usize,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Close,
    /// Leave the app.
    Quit,
    Back,
    Tab(usize),
    // Reading.
    OpenSearch,
    /// Tap in the search field: the cursor.
    QFocus(usize),
    QClear,
    Key(KeyPress),
    OpenHit(usize),
    MainPage,
    Random,
    OpenVisit(usize),
    Link(u32),
    OpenContents,
    Section(usize),
    OpenText,
    Size(usize),
    Face(usize),
    // The library.
    OpenBook(usize),
    BookInfo(usize),
    AskDelete(usize),
    Delete(usize),
    OpenCatalog,
    OpenLanguages,
    Language(usize),
    OpenProjects,
    Project(usize),
    OpenEdition(usize),
    Download(usize),
    Stop,
    Resume,
    Discard,
    Retry,
    WifiOn,
    // Where downloads are saved.
    OpenPlaces,
    Place(usize),
    /// Into a folder of the one shown.
    Into(usize),
    /// Save to the folder shown.
    UseFolder,
    /// Make a `wiki` folder in the one shown and save to it.
    MakeFolder,
    PagePrev,
    PageNext,
    /// Something arrived from the worker, or the article is set to its end.
    Changed,
    Redraw,
}

pub struct WikiApp {
    data: PathBuf,
    /// The folder downloads are saved to.
    pub dir: PathBuf,
    /// The `wiki` folder of the reader's books: where they are saved unless set otherwise.
    home_dir: PathBuf,
    volumes: Box<dyn Fn() -> Vec<Volume>>,
    /// The storage as it was when last shown.
    pub places: Vec<Volume>,
    /// The folder shown by the folder screen (inside `places[place]`).
    pub browse: PathBuf,
    pub place: usize,
    pub folders: Vec<String>,
    pub settings: Settings,
    pub history: History,
    pub books: Vec<Book>,
    zim: Option<Rc<Zim>>,
    /// The file being read, by name.
    pub zim_name: String,
    pub tab: Tab,
    pub screen: Screen,
    // Search.
    pub query: String,
    q_cursor: usize,
    /// The keyboard is up.
    pub typing: bool,
    kb: KeyboardState,
    pub hits: Vec<Hit>,
    // The article.
    pub reading: Option<Shared>,
    /// Content path and title of the article shown.
    pub cur: (String, String),
    trail: Vec<Step>,
    pub page: usize,
    /// A line shown under the page ("not in this edition").
    pub note: Option<String>,
    // The catalogue.
    pub editions: Load<Rc<Vec<Edition>>>,
    /// Editions of the list too large for the reader's storage.
    pub too_large: usize,
    pub langs: Vec<Language>,
    pub dl: Dl,
    /// The download begun last and not finished: offered again.
    pub pending: Option<Edition>,
    /// What the library says under its list (a download that finished or failed).
    pub lib_note: Option<String>,
    list_page: usize,
    sink: PageSink,
    worker: Worker,
    next_tag: u64,
    waiting: Option<u64>,
    /// Sim: wait for the worker inside a tick and set articles whole (the sim's clock is
    /// virtual, threads and the time setting takes are not).
    sim: bool,
    seed: u64,
    /// Demo: the article (and its page) to open with the first tick, when the screen's size is known.
    pub(crate) demo_open: Option<(String, usize)>,
    pub(crate) demo_then: Option<Screen>,
}

impl WikiApp {
    pub fn new(env: &AppEnv, worker: Worker) -> WikiApp {
        let data = env.data.clone();
        let home_dir = env.books.join(store::SUBDIR);
        let settings = Settings::load(&data);
        // The folder that was set, while it is there (a card may be out: then the reader's
        // own folder is used and the setting kept for when the card is back).
        let set = Some(PathBuf::from(&settings.folder))
            .filter(|p| !settings.folder.is_empty() && p.is_dir());
        let away = !settings.folder.is_empty() && set.is_none();
        let dir = set.unwrap_or_else(|| home_dir.clone());
        let volumes = volumes_of(env);
        let sim = env.platform == "sim";
        let seed = if sim {
            0x9e37_79b9_7f4a_7c15
        } else {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64 | 1)
        };
        let mut app = WikiApp {
            settings,
            places: volumes(),
            volumes,
            home_dir,
            browse: PathBuf::new(),
            place: 0,
            folders: Vec::new(),
            history: History::load(&data),
            books: Vec::new(),
            zim: None,
            zim_name: String::new(),
            tab: Tab::Read,
            screen: Screen::Home,
            query: String::new(),
            q_cursor: 0,
            typing: false,
            kb: KeyboardState::default(),
            hits: Vec::new(),
            reading: None,
            cur: Default::default(),
            trail: Vec::new(),
            page: 0,
            note: None,
            editions: Load::Idle,
            too_large: 0,
            langs: catalog::builtin_languages(),
            dl: Dl::Idle,
            pending: std::fs::read(data.join("download.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok()),
            lib_note: None,
            list_page: 0,
            sink: Rc::new(Cell::new(None)),
            worker,
            next_tag: 1,
            waiting: None,
            sim,
            seed,
            demo_open: None,
            demo_then: None,
            data,
            dir,
        };
        if away {
            app.lib_note = Some(format!("The folder set for downloads ({}) is not there now. They are saved on the reader until it is back.", app.settings.folder));
        }
        app.rescan();
        // The file read last, else the only one there is.
        let last = app
            .books
            .iter()
            .position(|b| b.name == app.settings.last && b.broken.is_none());
        if let Some(i) = last.or_else(|| app.books.iter().position(|b| b.broken.is_none())) {
            app.use_book(i);
        }
        if app
            .pending
            .as_ref()
            .is_some_and(|e| !worker::part_path(&app.dir, e).exists())
        {
            app.set_pending(None);
        }
        app
    }

    pub fn from_env(env: &AppEnv) -> WikiApp {
        WikiApp::new(env, Worker::system())
    }

    /// The wikis of the folder downloads go to, of the reader's own folder and of the `wiki`
    /// folder of every storage there is, so that changing the folder hides none.
    pub fn rescan(&mut self) {
        self.places = (self.volumes)();
        let mut dirs = vec![self.dir.clone(), self.home_dir.clone()];
        dirs.extend(self.places.iter().map(|v| v.root.join(store::SUBDIR)));
        self.books = store::libraries(&dirs);
    }

    /// The storage that holds a path (the one with the longest root).
    fn volume_of(&self, path: &Path) -> Option<&Volume> {
        self.places
            .iter()
            .filter(|v| path.starts_with(&v.root))
            .max_by_key(|v| v.root.as_os_str().len())
    }

    /// A path as it is shown: "SD card / wiki".
    pub fn shown(&self, path: &Path) -> String {
        match self.volume_of(path) {
            Some(v) => {
                let rest: Vec<String> = path
                    .strip_prefix(&v.root)
                    .map(|r| {
                        r.components()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                std::iter::once(v.label.clone())
                    .chain(rest)
                    .collect::<Vec<_>>()
                    .join(" / ")
            }
            None => path.to_string_lossy().into_owned(),
        }
    }

    /// "the reader", "the SD card": where downloads go.
    pub fn place_name(&self) -> String {
        format!(
            "the {}",
            self.volume_of(&self.dir)
                .map_or("reader".to_string(), |v| if v.label == "Reader" {
                    "reader".into()
                } else {
                    v.label.clone()
                })
        )
    }

    /// The largest file the storage downloads go to can hold.
    pub fn max_file(&self) -> u64 {
        if self.volume_of(&self.dir).is_none_or(|v| v.fat) {
            store::MAX_FILE
        } else {
            u64::MAX
        }
    }

    /// Why editions were left out of the list, and what would bring them in.
    pub fn too_large_note(&self) -> String {
        let n = self.too_large;
        let (are, them) = if n == 1 {
            ("edition is", "it")
        } else {
            ("editions are", "them")
        };
        let here = self
            .volume_of(&self.dir)
            .map_or("Reader".to_string(), |v| v.label.clone());
        let fmt = if here == "Reader" {
            "The reader's storage is".to_string()
        } else {
            format!("The {here} is formatted as")
        };
        let lead =
            format!("{n} larger {are} left out: {fmt} FAT32, which holds no file over 4 GB.");
        match self.places.iter().find(|v| !v.fat) {
            Some(v) => format!("{lead} Save downloads to the {} to get {them}.", v.label),
            None if here == "Reader" && self.places.len() < 2 => {
                format!("{lead} A card formatted as exFAT holds {them}.")
            }
            None => format!("{lead} A card formatted as exFAT (on a computer) holds {them}."),
        }
    }

    pub fn downloading(&self) -> bool {
        matches!(self.dl, Dl::Running { .. })
    }

    fn browse_to(&mut self, path: PathBuf) -> Flow {
        self.folders = store::subfolders(&path);
        self.browse = path;
        self.go(Screen::Folder)
    }

    /// The messages of the screens that choose where downloads go.
    fn place_msg(&mut self, msg: Msg) -> Flow {
        if self.downloading() {
            return Flow::Stay;
        }
        match msg {
            Msg::OpenPlaces => {
                self.places = (self.volumes)();
                self.go(Screen::Places)
            }
            Msg::Place(i) => match self.places.get(i).map(|v| v.root.clone()) {
                Some(root) => {
                    self.place = i;
                    self.browse_to(root)
                }
                None => Flow::Stay,
            },
            Msg::Into(i) => match self.folders.get(i) {
                Some(name) => self.browse_to(self.browse.join(name)),
                None => Flow::Stay,
            },
            Msg::UseFolder => self.set_folder(self.browse.clone()),
            Msg::MakeFolder => {
                let path = self.browse.join(store::SUBDIR);
                match std::fs::create_dir_all(&path) {
                    Ok(()) => self.set_folder(path),
                    Err(e) => {
                        self.lib_note = Some(format!("The folder could not be made: {e}."));
                        self.tab = Tab::Library;
                        self.go(Screen::Home)
                    }
                }
            }
            _ => Flow::Stay,
        }
    }

    /// Demo scenes: what a tap on the screens that choose the folder does.
    pub(crate) fn handle_demo(&mut self, msg: Msg) -> Flow {
        self.place_msg(msg)
    }

    /// Save downloads to `path` from now on.
    fn set_folder(&mut self, path: PathBuf) -> Flow {
        if self.downloading() || !path.is_dir() {
            return Flow::Stay;
        }
        if path != self.dir {
            // What was begun in the old folder is given up.
            if let Some(e) = self.pending.take() {
                let _ = std::fs::remove_file(worker::part_path(&self.dir, &e));
                self.set_pending(None);
            }
            self.dl = Dl::Idle;
            self.settings.folder = if path == self.home_dir {
                String::new()
            } else {
                path.to_string_lossy().into_owned()
            };
            self.settings.save(&self.data);
            self.dir = path;
            // What fits may be different there.
            self.editions = Load::Idle;
        }
        self.rescan();
        self.lib_note = Some(format!("Downloads are saved to {}.", self.shown(&self.dir)));
        self.tab = Tab::Library;
        self.go(Screen::Home)
    }

    fn set_pending(&mut self, e: Option<Edition>) {
        let path = self.data.join("download.json");
        match &e {
            Some(e) => {
                let _ = serde_json::to_vec(e)
                    .map_err(std::io::Error::other)
                    .and_then(|b| store::write_atomic(&path, &b));
            }
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
        self.pending = e;
    }

    /// Read from the file with this index of the library. False when it cannot be opened.
    fn use_book(&mut self, i: usize) -> bool {
        let Some(b) = self.books.get(i) else {
            return false;
        };
        if b.name == self.zim_name && self.zim.is_some() {
            return true;
        }
        match Zim::open(&b.path) {
            Ok(z) => {
                self.zim = Some(Rc::new(z));
                self.zim_name = b.name.clone();
                self.reading = None;
                self.trail.clear();
                self.cur = Default::default();
                self.query.clear();
                self.q_cursor = 0;
                self.hits.clear();
                if self.settings.last != self.zim_name {
                    self.settings.last = self.zim_name.clone();
                    self.settings.save(&self.data);
                }
                true
            }
            Err(e) => {
                self.lib_note = Some(format!("{} cannot be read: {e}.", b.title));
                false
            }
        }
    }

    /// The file being read.
    pub fn book(&self) -> Option<&Book> {
        self.zim.as_ref()?;
        self.books.iter().find(|b| b.name == self.zim_name)
    }

    /// The articles of the file being read that were read lately.
    pub fn visits(&self) -> Vec<&Visit> {
        self.history
            .visits
            .iter()
            .filter(|v| v.file == self.zim_name)
            .collect()
    }

    pub fn typo(&self) -> Typo {
        Typo {
            size: self.settings.size,
            serif: self.settings.serif,
        }
    }

    pub fn q_cursor(&self) -> usize {
        self.q_cursor
    }

    fn tag(&mut self) -> u64 {
        self.next_tag += 1;
        self.next_tag
    }

    fn go(&mut self, screen: Screen) -> Flow {
        self.screen = screen;
        self.list_page = 0;
        self.sink.set(None);
        Flow::Redraw(Change::Screen)
    }

    // ---------------------------------------------------------------- the article

    /// Width and height of the text of a page, as the article screen lays it out.
    fn page_size(cx: &Ctx) -> (u32, u32) {
        let (w, h) = cx.size();
        (
            w - 2 * MARGIN as u32,
            PageView::<Msg>::text_h(h - STATUS_H - HEADER_H - S as u32),
        )
    }

    /// Run `f` on the layout of the article shown.
    fn with_laid<R>(
        &mut self,
        cx: &mut Ctx,
        f: impl FnOnce(&mut page::Layouter, &mut rosie_app::rosie_ui::text::Text) -> R,
    ) -> Option<R> {
        let (w, h) = Self::page_size(cx);
        let typo = self.typo();
        let reading = self.reading.as_ref()?;
        let mut r = reading.borrow_mut();
        Some(f(r.laid_for(typo, w, h), cx.text_mut()))
    }

    /// The block the page shown begins with.
    fn here(&self) -> usize {
        let Some(r) = &self.reading else { return 0 };
        let r = r.borrow();
        r.laid
            .as_ref()
            .and_then(|l| l.pages.get(self.page))
            .map_or(0, |p| p.block)
    }

    /// Show the page that holds `block`.
    fn show_block(&mut self, block: usize, cx: &mut Ctx) {
        self.page = self.with_laid(cx, |l, t| l.page_of(t, block)).unwrap_or(0);
    }

    /// Open the article at a content path. `frag`: a section to show. `push`: remember the
    /// article left, for Back.
    fn open_article(&mut self, path: &str, frag: &str, push: bool, cx: &mut Ctx) -> Flow {
        let Some(zim) = self.zim.clone() else {
            return Flow::Stay;
        };
        let entry = zim
            .lookup(path)
            .and_then(|e| zim.resolve(e))
            .filter(|e| zim.is_article(e));
        let Some(e) = entry else {
            let name = path.rsplit('/').next().unwrap_or(path).replace('_', " ");
            self.note = Some(format!("\u{201c}{name}\u{201d} is not in this edition."));
            return Flow::Redraw(Change::Content);
        };
        let html = match zim.read(&e) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(err) => {
                self.note = Some(format!("The article could not be read: {err}."));
                return Flow::Redraw(Change::Content);
            }
        };
        let base = zim.content_path(&e);
        let doc = crate::html::article(&html, &e.title, &|src| Pictures::has(&zim, &base, src));
        if push && self.reading.is_some() && self.cur.0 != base {
            let block = self.here();
            self.trail.push(Step {
                path: self.cur.0.clone(),
                block,
            });
            if self.trail.len() > MAX_TRAIL {
                self.trail.remove(0);
            }
        }
        let title = if doc.title.is_empty() {
            e.title.clone()
        } else {
            doc.title.clone()
        };
        self.history.add(Visit {
            file: self.zim_name.clone(),
            path: base.clone(),
            title: title.clone(),
        });
        self.history.save(&self.data);
        self.cur = (base.clone(), title);
        self.reading = Some(Rc::new(RefCell::new(Reading {
            doc: Rc::new(doc),
            pictures: Pictures::new(zim, base),
            laid: None,
        })));
        self.page = 0;
        self.note = None;
        if self.sim {
            self.with_laid(cx, |l, t| l.finish(t));
        }
        if !frag.is_empty() {
            self.show_section(frag, cx);
        }
        self.go(Screen::Article)
    }

    /// Show the section a link names (`History`, `Early_life`).
    fn show_section(&mut self, frag: &str, cx: &mut Ctx) {
        let Some(r) = &self.reading else { return };
        let want = frag.replace('_', " ");
        let block = r
            .borrow()
            .doc
            .sections()
            .into_iter()
            .find(|(_, t, _)| *t == want)
            .map(|(_, _, b)| b);
        if let Some(b) = block {
            self.show_block(b, cx);
        }
    }

    fn follow(&mut self, link: u32, cx: &mut Ctx) -> Flow {
        let Some(href) = self
            .reading
            .as_ref()
            .and_then(|r| r.borrow().doc.links.get(link as usize).cloned())
        else {
            return Flow::Stay;
        };
        match target(&self.cur.0, &href) {
            Target::Page(p, frag) if p == self.cur.0 => {
                self.show_section(&frag, cx);
                Flow::Redraw(Change::Book)
            }
            Target::Page(p, frag) => self.open_article(&p, &frag, true, cx),
            Target::Here(frag) => {
                self.show_section(&frag, cx);
                Flow::Redraw(Change::Book)
            }
            Target::Outside => Flow::Stay,
        }
    }

    fn turn(&mut self, by: i32, cx: &mut Ctx) -> Flow {
        let want = self.page as i64 + by as i64;
        if want < 0 {
            return Flow::Stay;
        }
        let want = want as usize;
        let pages = self.with_laid(cx, |l, t| {
            l.ensure_page(t, want);
            l.pages.len()
        });
        if pages.is_none_or(|n| want >= n) {
            return Flow::Stay;
        }
        self.page = want;
        if self.note.take().is_some() {
            return Flow::Redraw(Change::Screen);
        }
        Flow::Redraw(Change::Book)
    }

    /// Text size or typeface changed: the article is set anew and stays where it was.
    fn retype(&mut self, cx: &mut Ctx) -> Flow {
        let block = self.here();
        self.settings.save(&self.data);
        if self.reading.is_some() {
            self.show_block(block, cx);
            if self.sim {
                self.with_laid(cx, |l, t| l.finish(t));
            }
        }
        Flow::Redraw(Change::Content)
    }

    // ---------------------------------------------------------------- search

    fn search(&mut self) {
        self.hits = self
            .zim
            .as_ref()
            .map(|z| z.suggest(&self.query, MAX_HITS))
            .unwrap_or_default();
        self.list_page = 0;
    }

    fn open_hit(&mut self, i: usize, cx: &mut Ctx) -> Flow {
        let Some(zim) = self.zim.clone() else {
            return Flow::Stay;
        };
        let Some(e) = self.hits.get(i).and_then(|h| zim.entry(h.index).ok()) else {
            return Flow::Stay;
        };
        self.typing = false;
        self.trail.clear();
        self.reading = None;
        self.open_article(&zim.content_path(&e), "", false, cx)
    }

    fn type_key(&mut self, k: KeyPress, cx: &mut Ctx) -> Flow {
        if self.screen != Screen::Search || !self.typing {
            return Flow::Stay;
        }
        let before = self.query.clone();
        match self.kb.apply_at(k, &mut self.query, &mut self.q_cursor) {
            Some(KeyPress::Enter) if !self.hits.is_empty() => self.open_hit(0, cx),
            Some(KeyPress::Enter) => Flow::Stay,
            Some(KeyPress::Hide) => {
                self.typing = false;
                Flow::Redraw(Change::Screen)
            }
            _ => {
                if self.query != before {
                    self.search();
                }
                Flow::Redraw(Change::Typing)
            }
        }
    }

    // ---------------------------------------------------------------- the catalogue

    fn ask_editions(&mut self) {
        let tag = self.tag();
        self.waiting = Some(tag);
        self.editions = Load::Loading;
        self.worker.request(Job::Editions {
            tag,
            lang: self.settings.lang.clone(),
            project: self.settings.project.clone(),
        });
    }

    fn open_catalog(&mut self) -> Flow {
        if !matches!(self.editions, Load::Ready(_) | Load::Loading) {
            self.ask_editions();
        }
        if self.langs.iter().all(|l| l.count == 0) {
            self.worker.request(Job::Languages);
        }
        self.go(Screen::Catalog)
    }

    pub fn edition(&self, i: usize) -> Option<Edition> {
        match &self.editions {
            Load::Ready(list) => list.get(i).cloned(),
            _ => None,
        }
    }

    /// Whether the library has this edition's file.
    pub fn has_edition(&self, e: &Edition) -> bool {
        let name = e.file_name();
        self.books.iter().any(|b| b.name == name)
    }

    /// Bytes of an edition that an unfinished download left.
    pub fn part_size(&self, e: &Edition) -> u64 {
        std::fs::metadata(worker::part_path(&self.dir, e)).map_or(0, |m| m.len())
    }

    pub fn free_space(&self) -> u64 {
        (self.worker.free)(&self.dir)
    }

    fn start_download(&mut self, edition: Edition) -> Flow {
        if matches!(self.dl, Dl::Running { .. }) {
            return Flow::Stay;
        }
        // One unfinished download is kept: starting another gives the first one up.
        if let Some(old) = self.pending.take().filter(|p| p.url != edition.url) {
            let _ = std::fs::remove_file(worker::part_path(&self.dir, &old));
        }
        let tag = self.tag();
        let progress = Arc::new(Progress::default());
        progress.set(self.part_size(&edition), edition.size);
        self.set_pending(Some(edition.clone()));
        self.lib_note = None;
        self.worker.request(Job::Download {
            tag,
            edition: edition.clone(),
            dir: self.dir.clone(),
            limit: self.max_file(),
            progress: progress.clone(),
        });
        self.dl = Dl::Running {
            edition,
            tag,
            progress,
            shown: 0,
        };
        Flow::Redraw(Change::Content)
    }

    fn take(&mut self, done: Done) {
        match done {
            Done::Editions(tag, r) => {
                if self.waiting != Some(tag) {
                    return;
                }
                self.waiting = None;
                self.editions = match r {
                    Ok(list) => {
                        let limit = self.max_file();
                        self.too_large = list.iter().filter(|e| !e.fits(limit)).count();
                        Load::Ready(Rc::new(
                            list.into_iter().filter(|e| e.fits(limit)).collect(),
                        ))
                    }
                    Err(e) => Load::Failed(e.message()),
                };
            }
            Done::Languages(l) => {
                if let Some(l) = l {
                    self.langs = l;
                }
            }
            Done::Download(tag, r) => {
                let Dl::Running {
                    edition, tag: t, ..
                } = &self.dl
                else {
                    return;
                };
                if *t != tag {
                    return;
                }
                let title = edition.title.clone();
                match r {
                    Ok(path) => {
                        self.set_pending(None);
                        self.dl = Dl::Idle;
                        self.rescan();
                        self.lib_note = Some(format!("{title} is ready to read."));
                        if self.zim.is_none() {
                            if let Some(i) = self.books.iter().position(|b| b.path == path) {
                                self.use_book(i);
                            }
                        }
                    }
                    Err(NetError::Cancelled) => self.dl = Dl::Idle,
                    Err(e) => {
                        if e == NetError::Damaged {
                            self.set_pending(None);
                        }
                        self.dl = Dl::Failed(e.message());
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- pages, back

    fn pages(&self) -> usize {
        self.sink.get().map_or(1, |i| i.pages)
    }

    fn turn_list(&mut self, by: i32) -> Flow {
        let page = (self.list_page as i64 + by as i64).clamp(0, self.pages() as i64 - 1) as usize;
        if page == self.list_page {
            return Flow::Stay;
        }
        self.list_page = page;
        Flow::Redraw(Change::Scroll)
    }

    pub fn list_page(&self) -> usize {
        self.list_page
    }

    /// Whether the screen shown turns pages.
    fn paged(&self) -> bool {
        match self.screen {
            Screen::Search => !self.typing,
            Screen::Text | Screen::DeleteBook(_) | Screen::Book(_) | Screen::Places => false,
            _ => true,
        }
    }

    fn back(&mut self, cx: &mut Ctx) -> Flow {
        match self.screen {
            Screen::Home => Flow::Exit(0),
            Screen::Search if self.typing && !self.hits.is_empty() => {
                self.typing = false;
                Flow::Redraw(Change::Screen)
            }
            Screen::Search => {
                self.typing = false;
                if self.reading.is_some() {
                    self.go(Screen::Article)
                } else {
                    self.go(Screen::Home)
                }
            }
            Screen::Article => match self.trail.pop() {
                Some(step) => {
                    let f = self.open_article(&step.path.clone(), "", false, cx);
                    self.show_block(step.block, cx);
                    f
                }
                None => {
                    self.reading = None;
                    self.note = None;
                    self.tab = Tab::Read;
                    self.go(Screen::Home)
                }
            },
            Screen::Contents | Screen::Text => self.go(Screen::Article),
            Screen::Languages | Screen::Projects | Screen::Edition(_) => self.go(Screen::Catalog),
            Screen::DeleteBook(i) => self.go(Screen::Book(i)),
            Screen::Folder => {
                // Up a folder; from the top of the storage, back to the list of storage.
                let top = self
                    .places
                    .get(self.place)
                    .is_none_or(|v| v.root == self.browse);
                match (top, self.browse.parent().map(Path::to_path_buf)) {
                    (false, Some(up)) => self.browse_to(up),
                    _ => self.go(Screen::Places),
                }
            }
            Screen::Catalog | Screen::Book(_) | Screen::Places => {
                self.tab = Tab::Library;
                self.go(Screen::Home)
            }
        }
    }

    fn handle(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        match msg {
            Msg::Close if self.screen == Screen::Home => Flow::Exit(0),
            Msg::Quit => Flow::Exit(0),
            Msg::Close | Msg::Back => self.back(cx),
            Msg::Tab(i) => {
                self.tab = if i == 0 { Tab::Read } else { Tab::Library };
                if self.tab == Tab::Library {
                    self.rescan();
                }
                self.go(Screen::Home)
            }
            Msg::OpenSearch => {
                self.typing = true;
                self.q_cursor = self.query.chars().count();
                self.go(Screen::Search)
            }
            Msg::QFocus(at) => {
                self.q_cursor = at.min(self.query.chars().count());
                let was = self.typing;
                self.typing = true;
                Flow::Redraw(if was { Change::Typing } else { Change::Screen })
            }
            Msg::QClear => {
                self.query.clear();
                self.q_cursor = 0;
                self.hits.clear();
                self.typing = true;
                Flow::Redraw(Change::Screen)
            }
            Msg::Key(k) => self.type_key(k, cx),
            Msg::OpenHit(i) => self.open_hit(i, cx),
            Msg::MainPage => {
                let Some(zim) = self.zim.clone() else {
                    return Flow::Stay;
                };
                match zim.main_page() {
                    Some(e) => {
                        self.trail.clear();
                        self.reading = None;
                        self.open_article(&zim.content_path(&e), "", false, cx)
                    }
                    None => Flow::Stay,
                }
            }
            Msg::Random => {
                let Some(zim) = self.zim.clone() else {
                    return Flow::Stay;
                };
                self.seed = self
                    .seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                match zim.random(self.seed) {
                    Some(e) => {
                        self.trail.clear();
                        self.reading = None;
                        self.open_article(&zim.content_path(&e), "", false, cx)
                    }
                    None => Flow::Stay,
                }
            }
            Msg::OpenVisit(i) => match self.visits().get(i).map(|v| v.path.clone()) {
                Some(p) => {
                    self.trail.clear();
                    self.reading = None;
                    match self.open_article(&p, "", false, cx) {
                        // Gone from the file (another edition under the same name).
                        Flow::Redraw(Change::Content) => {
                            self.note = None;
                            self.history
                                .visits
                                .retain(|v| !(v.file == self.zim_name && v.path == p));
                            self.history.save(&self.data);
                            Flow::Redraw(Change::Screen)
                        }
                        f => f,
                    }
                }
                None => Flow::Stay,
            },
            Msg::Link(l) => self.follow(l, cx),
            Msg::OpenContents if self.reading.is_some() => self.go(Screen::Contents),
            Msg::Section(block) => {
                self.show_block(block, cx);
                self.go(Screen::Article)
            }
            Msg::OpenText if self.reading.is_some() => self.go(Screen::Text),
            Msg::OpenContents | Msg::OpenText => Flow::Stay,
            Msg::Size(i) => {
                self.settings.size = TextSize::ALL[i.min(3)];
                self.retype(cx)
            }
            Msg::Face(i) => {
                self.settings.serif = i == 0;
                self.retype(cx)
            }
            Msg::OpenBook(i) => {
                if self.use_book(i) {
                    self.tab = Tab::Read;
                    self.lib_note = None;
                }
                self.go(Screen::Home)
            }
            Msg::BookInfo(i) if i < self.books.len() => self.go(Screen::Book(i)),
            Msg::AskDelete(i) if i < self.books.len() => self.go(Screen::DeleteBook(i)),
            Msg::BookInfo(_) | Msg::AskDelete(_) => Flow::Stay,
            Msg::Delete(i) => {
                if let Some(b) = self.books.get(i).cloned() {
                    if b.name == self.zim_name {
                        // Close the file before it goes.
                        self.zim = None;
                        self.zim_name.clear();
                        self.reading = None;
                        self.trail.clear();
                    }
                    let _ = std::fs::remove_file(&b.path);
                    self.history.forget(&b.name);
                    self.history.save(&self.data);
                    self.rescan();
                    if self.zim.is_none() {
                        if let Some(i) = self.books.iter().position(|b| b.broken.is_none()) {
                            self.use_book(i);
                        }
                    }
                    self.lib_note = Some(format!("{} was deleted.", b.title));
                }
                self.tab = Tab::Library;
                self.go(Screen::Home)
            }
            Msg::OpenCatalog => self.open_catalog(),
            Msg::OpenLanguages => self.go(Screen::Languages),
            Msg::Language(i) => {
                if let Some(l) = self.langs.get(i) {
                    if l.code != self.settings.lang {
                        self.settings.lang = l.code.clone();
                        self.settings.save(&self.data);
                        self.ask_editions();
                    }
                }
                self.go(Screen::Catalog)
            }
            Msg::OpenProjects => self.go(Screen::Projects),
            Msg::Project(i) => {
                if let Some((code, _)) = catalog::PROJECTS.get(i) {
                    if *code != self.settings.project {
                        self.settings.project = code.to_string();
                        self.settings.save(&self.data);
                        self.ask_editions();
                    }
                }
                self.go(Screen::Catalog)
            }
            Msg::OpenEdition(i) if self.edition(i).is_some() => {
                if matches!(self.dl, Dl::Failed(_)) {
                    self.dl = Dl::Idle;
                }
                self.go(Screen::Edition(i))
            }
            Msg::OpenEdition(_) => Flow::Stay,
            Msg::Download(i) => match self.edition(i) {
                Some(e) => self.start_download(e),
                None => Flow::Stay,
            },
            Msg::Stop => {
                if let Dl::Running { progress, .. } = &self.dl {
                    progress.cancel();
                }
                Flow::Stay
            }
            Msg::Resume => match self.pending.clone() {
                Some(e) => self.start_download(e),
                None => Flow::Stay,
            },
            Msg::Discard => {
                if let (Some(e), false) =
                    (self.pending.clone(), matches!(self.dl, Dl::Running { .. }))
                {
                    let _ = std::fs::remove_file(worker::part_path(&self.dir, &e));
                    self.set_pending(None);
                    self.dl = Dl::Idle;
                    self.lib_note = None;
                }
                Flow::Redraw(Change::Content)
            }
            Msg::Retry => {
                self.ask_editions();
                Flow::Redraw(Change::Content)
            }
            Msg::WifiOn => {
                if let Some(w) = cx.platform_mut().wifi.as_mut() {
                    let _ = w.set_enabled(true);
                }
                Flow::Redraw(Change::Content)
            }
            Msg::OpenPlaces | Msg::Place(_) | Msg::Into(_) | Msg::UseFolder | Msg::MakeFolder => {
                self.place_msg(msg)
            }
            Msg::PagePrev | Msg::PageNext if self.screen == Screen::Article => {
                self.turn(if matches!(msg, Msg::PageNext) { 1 } else { -1 }, cx)
            }
            Msg::PagePrev => self.turn_list(-1),
            Msg::PageNext => self.turn_list(1),
            Msg::Changed => Flow::Redraw(Change::Content),
            Msg::Redraw => Flow::Redraw(Change::Screen),
        }
    }

    /// Whether the screen shown has the download's progress on it.
    fn shows_download(&self) -> bool {
        matches!(self.screen, Screen::Edition(_))
            || (self.screen == Screen::Home && self.tab == Tab::Library)
    }
}

impl RosieApp for WikiApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        self.main_view(cx)
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        self.handle(msg, cx)
    }

    /// A USB keyboard types into the search field.
    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        if !key.down {
            return None;
        }
        if self.screen == Screen::Search && self.typing {
            if let Some(k) = key.key_press() {
                return Some(Msg::Key(k));
            }
        }
        rosie_app::rosie_platform::nav_key(key.code, key.mods).and_then(|k| self.key(k, cx))
    }

    fn devices_changed(&mut self, _keyboards: u8, _pointers: u8, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Redraw)
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        match key {
            Key::Back => Some(Msg::Back),
            Key::Home => Some(Msg::Quit),
            Key::PageForward if self.paged() => Some(Msg::PageNext),
            Key::PageBack if self.paged() => Some(Msg::PagePrev),
            _ => None,
        }
    }

    fn swipe(&mut self, dir: Dir, _cx: &mut Ctx) -> Option<Msg> {
        match dir {
            Dir::Left if self.paged() => Some(Msg::PageNext),
            Dir::Right if self.paged() => Some(Msg::PagePrev),
            _ => None,
        }
    }

    fn tick(&mut self, cx: &mut Ctx) -> Option<Msg> {
        let wait = self.sim.then_some(Duration::from_secs(30));
        let done = self.worker.poll(wait);
        let mut any = !done.is_empty();
        if let Some((path, page)) = self.demo_open.take() {
            let _ = self.open_article(&path, "", false, cx);
            let _ = self.turn(page as i32, cx);
            if let Some(s) = self.demo_then.take() {
                self.screen = s;
            }
            return Some(Msg::Redraw);
        }
        done.into_iter().for_each(|d| self.take(d));
        // A running download moves its bar with every hundredth (at least 2 MB).
        let shows = self.shows_download();
        if let Dl::Running {
            progress, shown, ..
        } = &mut self.dl
        {
            let got = progress.got();
            let step = (progress.total() / 100).max(2 << 20);
            if got >= *shown + step || (progress.checking() && *shown != u64::MAX) {
                *shown = if progress.checking() { u64::MAX } else { got };
                any |= shows;
            }
        }
        // The rest of the article is set while it is read; then its page count is known.
        if self.screen == Screen::Article {
            let finished = self.with_laid(cx, |l, t| !l.done && l.work(t, LAYOUT_SLICE));
            any |= finished == Some(true);
        }
        any.then_some(Msg::Changed)
    }

    fn tick_every(&self) -> Option<Duration> {
        // Never None: the SDK only keeps ticking an app that ticked from the start.
        let setting = self.screen == Screen::Article
            && self
                .reading
                .as_ref()
                .is_some_and(|r| r.borrow().laid.as_ref().is_some_and(|l| !l.done));
        Some(Duration::from_millis(if self.worker.busy() || setting {
            FAST_MS
        } else {
            IDLE_MS
        }))
    }
}
