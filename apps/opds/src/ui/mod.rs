//! The app: state, messages and what each one does. Screens are in `views`.

pub mod demo;
mod views;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rosie_app::rosie_platform::Key;
use rosie_app::rosie_ui::canvas::GreyImage;
use rosie_app::rosie_ui::gesture::Dir;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::widget::{El, KeyPress, KeyboardState, PageSink};
use rosie_app::{AppEnv, Ctx, Flow, RosieApp, TypedKey};

use crate::directory::CATALOGS;
use crate::net::{Auth, NetError};
use crate::opds::{Entry, Feed, Search};
use crate::store::{self, Downloads, Saved, Sources};
use crate::url;
use crate::worker::{Done, Job, Login, Opened, Progress, Worker};

const FAST_MS: u64 = 250;
const IDLE_MS: u64 = 1000;
/// Deepest pile of shelves kept for Back.
const MAX_DEPTH: usize = 40;
/// A running download redraws when this much more has arrived (of a file of unknown size).
const STEP_BYTES: u64 = 512 << 10;

/// The fields of the add form.
pub const F_URL: usize = 0;
pub const F_USER: usize = 1;
pub const F_PASS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Catalogs,
    Downloads,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    /// The form to add a catalog (or change one).
    Add,
    Browse,
    Book,
    /// A catalog's details.
    Source(u32),
    RemoveSource(u32),
    /// Delete the downloaded book with this index.
    RemoveBook(usize),
}

#[derive(Clone, Debug)]
pub enum Load<T> {
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

/// How a shelf was asked for, to ask again.
#[derive(Clone, Debug)]
enum How {
    Url(String),
    Search(Search, String),
}

/// One shelf of the catalog being browsed.
pub struct Shelf {
    pub title: String,
    how: How,
    /// Where the document came from: the base of what is opened from it.
    pub feed: Load<Rc<Feed>>,
    /// The state of "More": getting the next part, or why that failed.
    pub more: Load<()>,
    /// The page of the list shown, kept for coming back.
    page: usize,
    /// The catalog refused the login (the error offers to change it).
    pub login_failed: bool,
}

impl Shelf {
    /// What was searched for, when the shelf is the result of a search.
    pub fn searched(&self) -> Option<&str> {
        match &self.how {
            How::Search(_, terms) => Some(terms),
            How::Url(_) => None,
        }
    }
}

pub enum Dl {
    Idle,
    Running {
        file: usize,
        tag: u64,
        progress: Arc<Progress>,
        shown: u64,
    },
    Failed(String),
}

/// The book being looked at.
pub struct Open {
    pub entry: Entry,
    pub cover: Load<Rc<GreyImage>>,
    pub dl: Dl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    /// The catalog being added.
    Probe,
    /// The shelf on top of the pile.
    Shelf,
    /// The next part of the shelf on top.
    More,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddPhase {
    Idle,
    Checking,
    Failed(String),
}

#[derive(Clone, Debug)]
pub enum Msg {
    Close,
    /// Home: leave.
    Quit,
    Back,
    Tab(usize),
    /// Open the add form.
    Add,
    /// Tap in a field of the add form: (field, cursor).
    Field(usize, usize),
    TogglePass,
    Submit,
    /// Add the public catalog with this index.
    Pick(usize),
    OpenSource(u32),
    Source(u32),
    EditSource(u32),
    AskRemoveSource(u32),
    RemoveSource(u32),
    /// Open the entry with this index of the shelf shown.
    OpenEntry(usize),
    More,
    QFocus(usize),
    QClear,
    Key(KeyPress),
    Retry,
    /// Change the login of the catalog being browsed.
    FixLogin,
    WifiOn,
    /// Download the file with this index of the open book.
    Download(usize),
    Cancel,
    /// Open the downloaded file with this index of the open book in the reader.
    Read(usize),
    OpenRelated(usize),
    OpenSaved(usize),
    AskDelete(usize),
    Delete(usize),
    PagePrev,
    PageNext,
    /// Something arrived from the worker.
    Changed,
    Redraw,
}

pub struct OpdsApp {
    data: PathBuf,
    books: PathBuf,
    pub sources: Sources,
    pub downloads: Downloads,
    pub tab: Tab,
    pub screen: Screen,
    // The add form.
    pub fields: [String; 3],
    cursors: [usize; 3],
    pub focus: Option<usize>,
    pub show_pass: bool,
    pub phase: AddPhase,
    /// The catalog the form changes; None: it adds one.
    pub editing: Option<u32>,
    // Browsing.
    /// The catalog being browsed and its login.
    login: Login,
    catalog_title: String,
    catalog_id: Option<u32>,
    pub shelves: Vec<Shelf>,
    pub query: String,
    q_cursor: usize,
    pub q_open: bool,
    pub open: Option<Open>,
    /// What a note under the downloads list says (a book that could not be opened).
    pub note: Option<String>,
    kb: KeyboardState,
    page: usize,
    sink: PageSink,
    worker: Worker,
    next_tag: u64,
    waiting: Option<(u64, Want)>,
    /// Downloads on their way: what to remember of the book when the file is there.
    arriving: Vec<(u64, Saved)>,
    /// Sim: wait for the worker inside a tick (the sim's clock is virtual, threads are not).
    sim: bool,
}

impl OpdsApp {
    pub fn new(env: &AppEnv, worker: Worker) -> OpdsApp {
        let data = env.data.clone();
        OpdsApp {
            sources: Sources::load(&data),
            downloads: Downloads::load(&data),
            books: env.books.clone(),
            tab: Tab::Catalogs,
            screen: Screen::Home,
            fields: Default::default(),
            cursors: [0; 3],
            focus: None,
            show_pass: false,
            phase: AddPhase::Idle,
            editing: None,
            login: Login::default(),
            catalog_title: String::new(),
            catalog_id: None,
            shelves: Vec::new(),
            query: String::new(),
            q_cursor: 0,
            q_open: false,
            open: None,
            note: None,
            kb: KeyboardState::default(),
            page: 0,
            sink: Rc::new(Cell::new(None)),
            worker,
            next_tag: 1,
            waiting: None,
            arriving: Vec::new(),
            sim: env.platform == "sim",
            data,
        }
    }

    pub fn from_env(env: &AppEnv) -> OpdsApp {
        OpdsApp::new(env, Worker::system())
    }

    /// The folder downloads go to.
    pub fn books_dir(&self) -> PathBuf {
        self.books.join(store::BOOKS_SUBDIR)
    }

    fn tag(&mut self) -> u64 {
        self.next_tag += 1;
        self.next_tag
    }

    fn go(&mut self, screen: Screen) -> Flow {
        self.screen = screen;
        self.page = 0;
        self.sink.set(None);
        Flow::Redraw(Change::Screen)
    }

    /// Whether a text field has the keyboard.
    pub fn typing(&self) -> bool {
        (self.screen == Screen::Add && self.focus.is_some())
            || (self.screen == Screen::Browse && self.q_open)
    }

    pub fn cursor(&self, field: usize) -> usize {
        self.cursors[field.min(2)]
    }

    pub fn q_cursor(&self) -> usize {
        self.q_cursor
    }

    pub fn catalog_title(&self) -> &str {
        &self.catalog_title
    }

    // ---------------------------------------------------------------- the add form

    fn open_form(&mut self, editing: Option<u32>) -> Flow {
        self.editing = editing;
        self.fields = Default::default();
        if let Some(s) = editing.and_then(|id| self.sources.get(id)) {
            self.fields = [s.url.clone(), s.user.clone(), s.pass.clone()];
        }
        self.cursors = [
            self.fields[0].chars().count(),
            self.fields[1].chars().count(),
            self.fields[2].chars().count(),
        ];
        self.focus = None;
        self.show_pass = false;
        self.phase = AddPhase::Idle;
        self.go(Screen::Add)
    }

    /// The addresses to try for what was typed: as typed with a scheme, else https then http.
    pub fn candidates(input: &str) -> Vec<String> {
        let s = input.trim();
        let s = s.strip_prefix("opds://").unwrap_or(s);
        if s.contains("://") {
            return url::from_input(s)
                .map(|u| vec![u.to_string()])
                .unwrap_or_default();
        }
        match url::from_input(s) {
            Some(u) => vec![
                u.to_string(),
                format!("http://{}", &u.to_string()["https://".len()..]),
            ],
            None => Vec::new(),
        }
    }

    fn submit(&mut self) -> Flow {
        let urls = Self::candidates(&self.fields[F_URL]);
        self.focus = None;
        if urls.is_empty() {
            self.phase = AddPhase::Failed("That does not look like an address. A catalog\u{2019}s address looks like example.org/opds.".into());
            return Flow::Redraw(Change::Screen);
        }
        let (user, pass) = (
            self.fields[F_USER].trim().to_string(),
            self.fields[F_PASS].clone(),
        );
        let auth = (!user.is_empty() || !pass.is_empty()).then_some(Auth { user, pass });
        let tag = self.tag();
        self.waiting = Some((tag, Want::Probe));
        self.phase = AddPhase::Checking;
        self.login = Login {
            catalog: String::new(),
            auth,
        };
        self.worker.request(Job::Feed {
            tag,
            urls,
            login: self.login.clone(),
        });
        Flow::Redraw(Change::Screen)
    }

    /// The catalog asked for is there: keep it and show it.
    fn added(&mut self, o: Opened) {
        let auth = self.login.auth.clone();
        let Some(id) = self.sources.put(&o.feed.title, &o.url, auth.clone()) else {
            self.phase = AddPhase::Failed(format!(
                "There is room for {} catalogs. Remove one first.",
                store::MAX_SOURCES
            ));
            return;
        };
        // A changed address made a new entry: the old one goes.
        if let Some(old) = self.editing.take().filter(|old| *old != id) {
            self.sources.remove(old);
        }
        self.sources.save(&self.data);
        self.phase = AddPhase::Idle;
        let title = self
            .sources
            .get(id)
            .map(|s| s.title.clone())
            .unwrap_or_default();
        self.enter(id, title.clone(), o.url.clone(), auth);
        self.shelves = vec![Shelf {
            title,
            how: How::Url(o.url),
            feed: Load::Ready(Rc::new(o.feed)),
            more: Load::Idle,
            page: 0,
            login_failed: false,
        }];
        let _ = self.go(Screen::Browse);
    }

    // ---------------------------------------------------------------- browsing

    /// Start browsing a catalog: its login is what requests carry from here on.
    fn enter(&mut self, id: u32, title: String, url: String, auth: Option<Auth>) {
        self.catalog_id = Some(id);
        self.catalog_title = title;
        self.login = Login { catalog: url, auth };
        self.shelves.clear();
        self.query.clear();
        self.q_cursor = 0;
        self.q_open = false;
    }

    fn open_source(&mut self, id: u32) -> Flow {
        let Some(s) = self.sources.get(id).cloned() else {
            return Flow::Stay;
        };
        self.enter(s.id, s.title.clone(), s.url.clone(), s.auth());
        self.push(s.title, How::Url(s.url))
    }

    /// Put a shelf on the pile and ask for it.
    fn push(&mut self, title: String, how: How) -> Flow {
        if let Some(top) = self.shelves.last_mut() {
            top.page = self.page;
        }
        if self.shelves.len() >= MAX_DEPTH {
            self.shelves.remove(1.min(self.shelves.len() - 1));
        }
        self.shelves.push(Shelf {
            title,
            how,
            feed: Load::Loading,
            more: Load::Idle,
            page: 0,
            login_failed: false,
        });
        self.q_open = false;
        self.query.clear();
        self.q_cursor = 0;
        self.ask();
        self.go(Screen::Browse)
    }

    /// Ask the worker for the shelf on top.
    fn ask(&mut self) {
        let tag = self.tag();
        let Some(top) = self.shelves.last_mut() else {
            return;
        };
        top.feed = Load::Loading;
        top.more = Load::Idle;
        top.login_failed = false;
        let login = self.login.clone();
        let job = match top.how.clone() {
            How::Url(u) => Job::Feed {
                tag,
                urls: vec![u],
                login,
            },
            How::Search(search, terms) => Job::Search {
                tag,
                search,
                terms,
                login,
            },
        };
        self.waiting = Some((tag, Want::Shelf));
        self.worker.request(job);
    }

    pub fn shelf(&self) -> Option<&Shelf> {
        self.shelves.last()
    }

    fn feed(&self) -> Option<Rc<Feed>> {
        match &self.shelves.last()?.feed {
            Load::Ready(f) => Some(f.clone()),
            _ => None,
        }
    }

    fn more(&mut self) -> Flow {
        let Some(next) = self.feed().and_then(|f| f.next.clone()) else {
            return Flow::Stay;
        };
        let tag = self.tag();
        let Some(top) = self.shelves.last_mut() else {
            return Flow::Stay;
        };
        if matches!(top.more, Load::Loading) {
            return Flow::Stay;
        }
        top.more = Load::Loading;
        self.waiting = Some((tag, Want::More));
        self.worker.request(Job::Feed {
            tag,
            urls: vec![next],
            login: self.login.clone(),
        });
        Flow::Redraw(Change::Content)
    }

    fn run_search(&mut self) -> Flow {
        let terms = self.query.trim().to_string();
        self.q_open = false;
        let Some(search) = self.feed().and_then(|f| f.search.clone()) else {
            return Flow::Redraw(Change::Screen);
        };
        if terms.is_empty() {
            return Flow::Redraw(Change::Screen);
        }
        self.push(
            format!("\u{201c}{terms}\u{201d}"),
            How::Search(search, terms),
        )
    }

    fn open_book(&mut self, entry: Entry) -> Flow {
        if let Some(top) = self.shelves.last_mut() {
            top.page = self.page;
        }
        let pic = entry.picture().to_string();
        let cover = if pic.is_empty() {
            Load::Idle
        } else {
            self.worker.request(Job::Cover {
                url: pic,
                login: self.login.clone(),
            });
            Load::Loading
        };
        self.open = Some(Open {
            entry,
            cover,
            dl: Dl::Idle,
        });
        self.go(Screen::Book)
    }

    fn start_download(&mut self, i: usize) -> Flow {
        let tag = self.tag();
        let dir = self.books_dir();
        let from = self.catalog_title.clone();
        let Some(o) = self.open.as_mut() else {
            return Flow::Stay;
        };
        let Some(f) = o.entry.files.get(i).cloned() else {
            return Flow::Stay;
        };
        if matches!(o.dl, Dl::Running { .. }) {
            return Flow::Stay;
        }
        let progress = Arc::new(Progress::default());
        let (title, author) = (o.entry.title.clone(), o.entry.author_line());
        o.dl = Dl::Running {
            file: i,
            tag,
            progress: progress.clone(),
            shown: 0,
        };
        self.arriving.push((
            tag,
            Saved {
                title: title.clone(),
                author: author.clone(),
                path: PathBuf::new(),
                href: f.href.clone(),
                from,
            },
        ));
        let stem = store::book_stem(&title, o.entry.authors.first().map_or("", String::as_str));
        self.worker.request(Job::Download {
            tag,
            url: f.href,
            login: self.login.clone(),
            dir,
            stem,
            format: f.format,
            progress,
        });
        Flow::Redraw(Change::Content)
    }

    /// Stop the download of the open book, if one runs.
    fn cancel(&mut self) {
        if let Some(Open {
            dl: Dl::Running { progress, .. },
            ..
        }) = &self.open
        {
            progress.cancel();
        }
    }

    fn take(&mut self, done: Done) {
        match done {
            Done::Feed(tag, r) => {
                let Some((_, want)) = self.waiting.filter(|(t, _)| *t == tag) else {
                    return;
                };
                self.waiting = None;
                match (want, r) {
                    (Want::Probe, Ok(o)) if self.screen == Screen::Add => self.added(o),
                    (Want::Probe, Err(e)) => self.phase = AddPhase::Failed(e.message()),
                    (Want::Probe, Ok(_)) => self.phase = AddPhase::Idle,
                    (Want::Shelf, r) => {
                        let Some(top) = self.shelves.last_mut() else {
                            return;
                        };
                        match r {
                            Ok(o) => {
                                if top.title.trim().is_empty() {
                                    top.title = o.feed.title.clone();
                                }
                                top.feed = Load::Ready(Rc::new(o.feed));
                            }
                            Err(e) => {
                                top.login_failed = e == NetError::Login;
                                top.feed = Load::Failed(e.message());
                            }
                        }
                    }
                    (Want::More, r) => {
                        let Some(top) = self.shelves.last_mut() else {
                            return;
                        };
                        let Load::Ready(feed) = &mut top.feed else {
                            return;
                        };
                        match r {
                            Ok(o) => {
                                let f = Rc::make_mut(feed);
                                // A catalog whose "next" leads nowhere new must not loop.
                                f.next = o.feed.next.filter(|n| {
                                    Some(n) != f.next.as_ref() && !o.feed.entries.is_empty()
                                });
                                f.entries.extend(o.feed.entries);
                                top.more = Load::Idle;
                            }
                            Err(e) => top.more = Load::Failed(e.message()),
                        }
                    }
                }
            }
            Done::Cover(url, img) => {
                if let Some(o) = self
                    .open
                    .as_mut()
                    .filter(|o| o.entry.picture() == url && matches!(o.cover, Load::Loading))
                {
                    o.cover = img.map_or(Load::Idle, |i| Load::Ready(Rc::new(i)));
                }
            }
            Done::Download(tag, r) => {
                let meta = self
                    .arriving
                    .iter()
                    .position(|(t, _)| *t == tag)
                    .map(|i| self.arriving.remove(i).1);
                let ok = r.is_ok();
                let why = match r {
                    Ok(path) => {
                        if let Some(mut saved) = meta {
                            saved.path = path;
                            self.downloads.add(saved);
                            self.downloads.save(&self.data);
                        }
                        None
                    }
                    Err(NetError::Cancelled) => None,
                    Err(e) => Some(e.message()),
                };
                if let Some(o) = self
                    .open
                    .as_mut()
                    .filter(|o| matches!(o.dl, Dl::Running { tag: t, .. } if t == tag))
                {
                    o.dl = why.map_or(Dl::Idle, Dl::Failed);
                } else if let (Some(why), false) = (why, ok) {
                    self.note = Some(why);
                }
            }
        }
    }

    // ---------------------------------------------------------------- pages, back

    fn pages(&self) -> usize {
        self.sink.get().map_or(1, |i| i.pages)
    }

    fn turn_page(&mut self, by: i32) -> Flow {
        let page = (self.page as i64 + by as i64).clamp(0, self.pages() as i64 - 1) as usize;
        if page == self.page {
            return Flow::Stay;
        }
        self.page = page;
        Flow::Redraw(Change::Content)
    }

    /// Whether the screen shown is a list that turns pages.
    fn paged(&self) -> bool {
        !self.typing()
            && !matches!(
                self.screen,
                Screen::RemoveSource(_) | Screen::RemoveBook(_) | Screen::Source(_)
            )
    }

    fn back(&mut self) -> Flow {
        match self.screen {
            Screen::Add if self.focus.is_some() => {
                self.focus = None;
                Flow::Redraw(Change::Screen)
            }
            Screen::Add => {
                self.waiting = None;
                self.phase = AddPhase::Idle;
                match self.editing.take() {
                    Some(id) if self.sources.get(id).is_some() => self.go(Screen::Source(id)),
                    _ => self.go(Screen::Home),
                }
            }
            Screen::Browse if self.q_open => {
                self.q_open = false;
                Flow::Redraw(Change::Screen)
            }
            Screen::Browse => {
                self.waiting = None;
                self.shelves.pop();
                match self.shelves.last() {
                    Some(top) => {
                        let page = top.page;
                        let f = self.go(Screen::Browse);
                        self.page = page;
                        f
                    }
                    None => self.go(Screen::Home),
                }
            }
            Screen::Book => {
                self.cancel();
                self.open = None;
                let page = self.shelves.last().map_or(0, |s| s.page);
                let f = self.go(if self.shelves.is_empty() {
                    Screen::Home
                } else {
                    Screen::Browse
                });
                self.page = page;
                f
            }
            Screen::RemoveSource(id) => self.go(Screen::Source(id)),
            Screen::Source(_) | Screen::RemoveBook(_) => self.go(Screen::Home),
            Screen::Home => Flow::Exit(0),
        }
    }

    fn read(&mut self, path: PathBuf, cx: &mut Ctx) -> Flow {
        if !path.is_file() {
            self.note = Some("The file is gone. It may have been deleted in the library.".into());
            self.downloads = Downloads::load(&self.data);
            self.downloads.save(&self.data);
            return Flow::Redraw(Change::Content);
        }
        self.cancel();
        match cx.open_in_reader(&path) {
            Flow::Stay => {
                self.note = Some("Could not hand the book to the reader.".into());
                Flow::Redraw(Change::Content)
            }
            f => f,
        }
    }

    fn type_key(&mut self, k: KeyPress) -> Flow {
        match self.screen {
            Screen::Add => {
                let Some(i) = self.focus else {
                    return Flow::Stay;
                };
                match self
                    .kb
                    .apply_at(k, &mut self.fields[i], &mut self.cursors[i])
                {
                    Some(KeyPress::Enter) => self.submit(),
                    Some(KeyPress::Hide) => {
                        self.focus = None;
                        Flow::Redraw(Change::Screen)
                    }
                    _ => {
                        if self.phase != AddPhase::Idle {
                            self.phase = AddPhase::Idle;
                        }
                        Flow::Redraw(Change::Content)
                    }
                }
            }
            Screen::Browse if self.q_open => {
                match self.kb.apply_at(k, &mut self.query, &mut self.q_cursor) {
                    Some(KeyPress::Enter) => self.run_search(),
                    Some(KeyPress::Hide) => {
                        self.q_open = false;
                        Flow::Redraw(Change::Screen)
                    }
                    _ => Flow::Redraw(Change::Content),
                }
            }
            _ => Flow::Stay,
        }
    }

    fn handle(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        match msg {
            Msg::Close if self.screen == Screen::Home => Flow::Exit(0),
            Msg::Quit => {
                self.cancel();
                Flow::Exit(0)
            }
            Msg::Close | Msg::Back => self.back(),
            Msg::Tab(i) => {
                self.tab = if i == 0 {
                    Tab::Catalogs
                } else {
                    Tab::Downloads
                };
                self.note = None;
                self.go(Screen::Home)
            }
            Msg::Add => self.open_form(None),
            Msg::Field(i, at) => {
                let i = i.min(2);
                self.cursors[i] = at.min(self.fields[i].chars().count());
                let was = self.focus.is_some();
                self.focus = Some(i);
                Flow::Redraw(if was { Change::Content } else { Change::Screen })
            }
            Msg::TogglePass => {
                self.show_pass = !self.show_pass;
                Flow::Redraw(Change::Content)
            }
            Msg::Submit => self.submit(),
            Msg::Pick(i) => match CATALOGS.get(i) {
                Some(c) => {
                    self.fields[F_URL] = c.url.to_string();
                    self.cursors[F_URL] = c.url.chars().count();
                    self.submit()
                }
                None => Flow::Stay,
            },
            Msg::OpenSource(id) => self.open_source(id),
            Msg::Source(id) if self.sources.get(id).is_some() => self.go(Screen::Source(id)),
            Msg::Source(_) => Flow::Stay,
            Msg::EditSource(id) => self.open_form(Some(id)),
            Msg::AskRemoveSource(id) => self.go(Screen::RemoveSource(id)),
            Msg::RemoveSource(id) => {
                self.sources.remove(id);
                self.sources.save(&self.data);
                self.go(Screen::Home)
            }
            Msg::OpenEntry(i) => {
                let Some(e) = self.feed().and_then(|f| f.entries.get(i).cloned()) else {
                    return Flow::Stay;
                };
                match e.nav.clone() {
                    Some(href) => self.push(e.title, How::Url(href)),
                    None => self.open_book(e),
                }
            }
            Msg::More => self.more(),
            Msg::QFocus(at) => {
                self.q_cursor = at.min(self.query.chars().count());
                let was = self.q_open;
                self.q_open = true;
                Flow::Redraw(if was { Change::Content } else { Change::Screen })
            }
            Msg::QClear => {
                self.query.clear();
                self.q_cursor = 0;
                Flow::Redraw(Change::Content)
            }
            Msg::Key(k) => self.type_key(k),
            Msg::Retry => {
                self.ask();
                Flow::Redraw(Change::Content)
            }
            Msg::FixLogin => match self.catalog_id {
                Some(id) if self.sources.get(id).is_some() => {
                    self.waiting = None;
                    self.shelves.clear();
                    self.open_form(Some(id))
                }
                _ => Flow::Stay,
            },
            Msg::WifiOn => {
                if let Some(w) = cx.platform_mut().wifi.as_mut() {
                    let _ = w.set_enabled(true);
                }
                Flow::Redraw(Change::Content)
            }
            Msg::Download(i) => self.start_download(i),
            Msg::Cancel => {
                self.cancel();
                Flow::Stay
            }
            Msg::Read(i) => {
                let path = self
                    .open
                    .as_ref()
                    .and_then(|o| o.entry.files.get(i))
                    .and_then(|f| self.downloads.find(&f.href))
                    .map(|s| s.path.clone());
                match path {
                    Some(p) => self.read(p, cx),
                    None => Flow::Stay,
                }
            }
            Msg::OpenRelated(i) => match self
                .open
                .as_ref()
                .and_then(|o| o.entry.related.get(i).cloned())
            {
                Some((title, href)) => {
                    self.cancel();
                    self.open = None;
                    self.push(title, How::Url(href))
                }
                None => Flow::Stay,
            },
            Msg::OpenSaved(i) => match self.downloads.books.get(i).map(|b| b.path.clone()) {
                Some(p) => self.read(p, cx),
                None => Flow::Stay,
            },
            Msg::AskDelete(i) if i < self.downloads.books.len() => self.go(Screen::RemoveBook(i)),
            Msg::AskDelete(_) => Flow::Stay,
            Msg::Delete(i) => {
                self.downloads.delete(i);
                self.downloads.save(&self.data);
                self.note = None;
                self.go(Screen::Home)
            }
            Msg::PagePrev => self.turn_page(-1),
            Msg::PageNext => self.turn_page(1),
            Msg::Changed => Flow::Redraw(Change::Content),
            Msg::Redraw => Flow::Redraw(Change::Screen),
        }
    }
}

impl RosieApp for OpdsApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        self.main_view(cx)
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        self.handle(msg, cx)
    }

    /// A USB keyboard types into the field that is open.
    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        if !key.down {
            return None;
        }
        if self.typing() {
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

    fn tick(&mut self, _cx: &mut Ctx) -> Option<Msg> {
        let wait = self.sim.then_some(Duration::from_secs(30));
        let done = self.worker.poll(wait);
        let mut any = !done.is_empty();
        done.into_iter().for_each(|d| self.take(d));
        // A running download moves its bar: every 5 %, or every half megabyte.
        if let Some(Open {
            dl: Dl::Running {
                progress, shown, ..
            },
            ..
        }) = self.open.as_mut()
        {
            let got = progress.got();
            let step = progress
                .total()
                .map_or(STEP_BYTES, |t| (t / 20).max(64 << 10));
            if got >= *shown + step {
                *shown = got;
                any = true;
            }
        }
        any.then_some(Msg::Changed)
    }

    fn tick_every(&self) -> Option<Duration> {
        // Never None: the SDK only keeps ticking an app that ticked from the start.
        Some(Duration::from_millis(if self.worker.busy() {
            FAST_MS
        } else {
            IDLE_MS
        }))
    }
}
