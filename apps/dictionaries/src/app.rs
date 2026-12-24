//! The Rosie UI: screens, messages, update and view. Downloads, unpacking, catalogue refresh
//! and test lookups run on worker threads; `tick` polls them and redraws only on a phase
//! change or a 5 % step, so the e-ink panel is not flashed for every kilobyte.

use crate::catalog::{Catalogue, Entry};
use crate::install::{self, fmt_size, InstallError, Installed, Paths, Phase, Record};
use crate::net::{Transport, UreqTransport};
use crate::refresh;
use rosie_app::rosie_platform::{nav_key, Key, WifiState};
use rosie_app::rosie_ui::icons::Icon;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, AppEnv, Ctx, Flow, RosieApp, TypedKey};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const PER_PAGE: usize = 8;
/// Characters per page of licence or lookup text.
const TEXT_PAGE: usize = 1100;
const CAT_MAX: u64 = 4 << 20;

pub type FreeFn = Arc<dyn Fn(&Path) -> io::Result<u64> + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Close,
    Back,
    Poll,
    Page(i32),
    OpenInstalled,
    OpenLanguage(String),
    OpenDict(String),
    Download(String),
    Cancel,
    AskRemove(String),
    Remove(String),
    Licence(String),
    TryWord(String),
    Key(KeyPress),
    /// USB keyboards attached: the on-screen keyboard hides while there is one.
    Keyboards(u8),
    CheckCatalogue,
    Dismiss,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Home,
    Installed,
    Language(String),
    /// A catalogue id, or the folder name of a dictionary added by hand.
    Detail(String),
    Licence(String),
    Remove(String),
    Lookup(String),
}

/// A download/install running on a thread.
struct Job {
    id: String,
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<(Phase, u64, u64)>>,
    handle: Option<JoinHandle<Result<Record, InstallError>>>,
    /// What was drawn last: phase and percent.
    shown: (Phase, u32),
}

enum LookupResult {
    Pending(JoinHandle<String>),
    Done(String),
}

pub struct DictApp {
    paths: Paths,
    cat: Catalogue,
    installed: Vec<Installed>,
    free: Option<u64>,
    screen: Screen,
    /// Screens to go back to.
    stack: Vec<(Screen, usize)>,
    page: usize,
    transport: Arc<dyn Transport>,
    free_fn: FreeFn,
    job: Option<Job>,
    refresh: Option<JoinHandle<Result<Option<Catalogue>, String>>>,
    lookup: Option<LookupResult>,
    query: String,
    kb: KeyboardState,
    hw: bool,
    notice: Option<String>,
    /// Wi-Fi checks use the platform when present (not in unit tests).
    check_wifi: bool,
}

/// The books root: `ROSIE_BOOKS`, or `<ROSIE_SIM_ROOT>/books` in the sim (as Files does).
pub fn books_root(env: &AppEnv) -> PathBuf {
    match (&env.sim_root, env.books == Path::new("/mnt/ext1")) {
        (Some(r), true) => r.join("books"),
        _ => env.books.clone(),
    }
}

impl DictApp {
    pub fn new(env: &AppEnv) -> DictApp {
        let paths = Paths::new(&books_root(env), &env.data);
        let free: FreeFn = Arc::new(|p: &Path| crate::download::free_space(p));
        DictApp::with(paths, Arc::new(UreqTransport::new()), free, true)
    }

    pub fn with(
        paths: Paths,
        transport: Arc<dyn Transport>,
        free_fn: FreeFn,
        check_wifi: bool,
    ) -> DictApp {
        let cat = load_catalogue(&paths.data);
        install::cleanup(&paths, &cat);
        let mut app = DictApp {
            paths,
            cat,
            installed: Vec::new(),
            free: None,
            screen: Screen::Home,
            stack: Vec::new(),
            page: 0,
            transport,
            free_fn,
            job: None,
            refresh: None,
            lookup: None,
            query: String::new(),
            kb: KeyboardState::default(),
            hw: false,
            notice: None,
            check_wifi,
        };
        app.rescan();
        app
    }

    pub fn screen(&self) -> &Screen {
        &self.screen
    }
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }
    pub fn catalogue(&self) -> &Catalogue {
        &self.cat
    }
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn rescan(&mut self) {
        self.installed = install::installed(&self.paths);
        self.free = install::free(&self.paths, &*self.free_fn);
    }

    fn record(&self, id: &str) -> Option<&Record> {
        self.installed
            .iter()
            .filter_map(|i| i.record.as_ref())
            .find(|r| r.id == id)
    }

    fn installed_dir(&self, id: &str) -> Option<&Installed> {
        self.installed.iter().find(|i| i.id() == id)
    }

    fn go(&mut self, s: Screen) -> Flow {
        let prev = std::mem::replace(&mut self.screen, s);
        self.stack.push((prev, self.page));
        self.page = 0;
        self.notice = None;
        Flow::Redraw(Change::Screen)
    }

    fn back(&mut self) -> Flow {
        self.lookup = None;
        match self.stack.pop() {
            Some((s, p)) => {
                self.screen = s;
                self.page = p;
                self.notice = None;
                Flow::Redraw(Change::Screen)
            }
            None => Flow::Exit(0),
        }
    }

    fn wifi_problem(&self, cx: &mut Ctx) -> Option<String> {
        if !self.check_wifi {
            return None;
        }
        let w = cx.platform_mut().wifi.as_mut()?;
        match w.status().map(|s| s.state) {
            Ok(WifiState::Connected) | Err(_) => None,
            Ok(WifiState::Off) => {
                Some("Wi-Fi is off. Turn it on in Rosie's quick settings, then try again.".into())
            }
            Ok(_) => Some(
                "Wi-Fi is not connected. Connect to a network in Rosie's settings, then try again."
                    .into(),
            ),
        }
    }

    fn start_install(&mut self, id: &str) {
        let Some(e) = self.cat.get(id).cloned() else {
            return;
        };
        if self.job.is_some() {
            self.notice =
                Some("Another download is running. Wait for it or cancel it first.".into());
            return;
        }
        let need = install::space_needed(&self.paths, &e);
        if let Some(have) = self.free {
            if have < need {
                self.notice = Some(InstallError::NoSpace { need, have }.message());
                return;
            }
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new((Phase::Download, 0, e.size)));
        let (t, paths, free, c2, p2) = (
            self.transport.clone(),
            self.paths.clone(),
            self.free_fn.clone(),
            cancel.clone(),
            progress.clone(),
        );
        let handle = std::thread::spawn(move || {
            install::install(
                &*t,
                &paths,
                &e,
                &*free,
                &mut |ph, d, tot| *p2.lock().unwrap() = (ph, d, tot),
                &c2,
            )
        });
        self.job = Some(Job {
            id: id.to_string(),
            cancel,
            progress,
            handle: Some(handle),
            shown: (Phase::Download, 0),
        });
        self.notice = None;
    }

    /// Polls the job; true when something visible changed.
    fn poll_job(&mut self) -> bool {
        let Some(job) = &mut self.job else {
            return false;
        };
        if job.handle.as_ref().is_some_and(|h| h.is_finished()) {
            let r = job
                .handle
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(InstallError::Io("the installer stopped".into())));
            let id = job.id.clone();
            self.job = None;
            self.rescan();
            self.notice = Some(match r {
                Ok(rec) => format!("Installed. Long-press a word in a book to look it up; choose \u{201c}{}\u{201d} in Settings, Reading, Dictionary if you have several.", rec.name),
                Err(e) => e.message(),
            });
            if self.screen != Screen::Detail(id.clone())
                && !matches!(self.screen, Screen::Lookup(_) | Screen::Licence(_))
            {
                // The result shows on the detail screen.
            }
            return true;
        }
        let (ph, d, t) = *job.progress.lock().unwrap();
        let pct = d.saturating_mul(100).checked_div(t).unwrap_or(0) as u32;
        let step = pct / 5 * 5;
        if ph != job.shown.0 || step != job.shown.1 {
            job.shown = (ph, step);
            return true;
        }
        false
    }

    fn start_refresh(&mut self) {
        if self.refresh.is_some() {
            return;
        }
        let (t, data, current) = (
            self.transport.clone(),
            self.paths.data.clone(),
            self.cat.version,
        );
        self.refresh = Some(std::thread::spawn(move || {
            refresh_catalogue(&*t, refresh::DEFAULT_BASE, &data, current)
        }));
        self.notice = Some("Checking for new dictionaries\u{2026}".into());
    }

    fn poll_refresh(&mut self) -> bool {
        if !self.refresh.as_ref().is_some_and(|h| h.is_finished()) {
            return false;
        }
        let r = self
            .refresh
            .take()
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err("failed".into()));
        self.notice = Some(match r {
            Ok(Some(c)) => {
                let n = c.dictionaries.len();
                self.cat = c;
                format!("The list was updated: {n} dictionaries.")
            }
            Ok(None) => "The list is up to date.".into(),
            Err(m) => m,
        });
        true
    }

    fn start_lookup(&mut self, id: &str) {
        let word = self.query.trim().to_string();
        if word.is_empty() {
            return;
        }
        let Some(ifo) = self.installed_dir(id).and_then(|i| i.ifos.first().cloned()) else {
            return;
        };
        self.page = 0;
        self.lookup = Some(LookupResult::Pending(std::thread::spawn(move || {
            lookup_text(&ifo, &word)
        })));
    }

    fn poll_lookup(&mut self) -> bool {
        if let Some(LookupResult::Pending(h)) = &self.lookup {
            if h.is_finished() {
                let Some(LookupResult::Pending(h)) = self.lookup.take() else {
                    unreachable!()
                };
                self.lookup = Some(LookupResult::Done(
                    h.join().unwrap_or_else(|_| "The lookup failed.".into()),
                ));
                return true;
            }
        }
        false
    }

    /// Shows a download in progress without running one (simulator screenshots).
    pub fn demo_progress(&mut self, id: &str, done: u64) {
        let total = self.cat.get(id).map(|e| e.size).unwrap_or(1);
        let progress = Arc::new(Mutex::new((Phase::Download, done, total)));
        self.job = Some(Job {
            id: id.into(),
            cancel: Arc::new(AtomicBool::new(false)),
            progress,
            handle: None,
            shown: (Phase::Download, 0),
        });
    }

    /// Waits for the worker threads (tests).
    pub fn settle(&mut self) {
        for _ in 0..6000 {
            let idle = self
                .job
                .as_ref()
                .is_none_or(|j| j.handle.as_ref().is_some_and(|h| h.is_finished()))
                && self.refresh.as_ref().is_none_or(|h| h.is_finished())
                && !matches!(&self.lookup, Some(LookupResult::Pending(h)) if !h.is_finished());
            if idle {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.poll_job();
        self.poll_refresh();
        self.poll_lookup();
    }

    /// Runs a message without a `Ctx` (tests): like `update` minus Wi-Fi checks.
    pub fn apply(&mut self, msg: Msg) {
        self.handle(msg, None);
    }

    fn handle(&mut self, msg: Msg, cx: Option<&mut Ctx>) -> Flow {
        let content = Flow::Redraw(Change::Content);
        match msg {
            Msg::Close => {
                if let Some(j) = &self.job {
                    j.cancel.store(true, Ordering::Relaxed);
                }
                Flow::Exit(0)
            }
            Msg::Back => {
                if matches!(self.screen, Screen::Home) {
                    return Flow::Stay;
                }
                self.back()
            }
            Msg::Poll => content,
            Msg::Page(d) => {
                let pages = self.pages();
                let p = (self.page as i32 + d).clamp(0, pages as i32 - 1) as usize;
                if p == self.page {
                    return Flow::Stay;
                }
                self.page = p;
                Flow::Redraw(Change::Screen)
            }
            Msg::OpenInstalled => self.go(Screen::Installed),
            Msg::OpenLanguage(l) => self.go(Screen::Language(l)),
            Msg::OpenDict(id) => {
                self.rescan();
                self.go(Screen::Detail(id))
            }
            Msg::Download(id) => {
                if let Some(w) = cx.and_then(|cx| self.wifi_problem(cx)) {
                    self.notice = Some(w);
                    return content;
                }
                self.start_install(&id);
                content
            }
            Msg::Cancel => {
                if let Some(j) = &self.job {
                    j.cancel.store(true, Ordering::Relaxed);
                    self.notice = Some("Cancelling\u{2026}".into());
                }
                content
            }
            Msg::AskRemove(id) => self.go(Screen::Remove(id)),
            Msg::Remove(id) => {
                let any = self.record(&id).is_none();
                let r = install::remove(&self.paths, &id, any);
                self.rescan();
                // Back to the detail (or list) screen.
                let _ = self.back();
                self.notice = Some(match r {
                    Ok(()) => "Removed.".into(),
                    Err(e) => e.message(),
                });
                if matches!(self.screen, Screen::Detail(ref d) if self.cat.get(d).is_none() && self.installed_dir(d).is_none())
                {
                    let _ = self.back();
                }
                Flow::Redraw(Change::Screen)
            }
            Msg::Licence(id) => self.go(Screen::Licence(id)),
            Msg::TryWord(id) => {
                if self.query.is_empty() {
                    self.query = self
                        .record(&id)
                        .map(|r| r.sample.clone())
                        .or_else(|| self.cat.get(&id).map(|e| e.sample.clone()))
                        .unwrap_or_default();
                }
                self.kb = KeyboardState::default();
                let f = self.go(Screen::Lookup(id.clone()));
                self.start_lookup(&id);
                f
            }
            Msg::Keyboards(n) => {
                if (n > 0) == self.hw {
                    return Flow::Stay;
                }
                self.hw = n > 0;
                Flow::Redraw(Change::Screen)
            }
            Msg::Key(k) => {
                let Screen::Lookup(id) = self.screen.clone() else {
                    return Flow::Stay;
                };
                if self.kb.apply(k, &mut self.query) == Some(KeyPress::Enter) {
                    self.start_lookup(&id);
                }
                content
            }
            Msg::CheckCatalogue => {
                if let Some(w) = cx.and_then(|cx| self.wifi_problem(cx)) {
                    self.notice = Some(w);
                    return content;
                }
                self.start_refresh();
                content
            }
            Msg::Dismiss => {
                self.notice = None;
                content
            }
        }
    }

    // ------------------------------------------------------------ lists

    fn rows(&self) -> usize {
        match &self.screen {
            Screen::Home => self.cat.languages().len() + 1,
            Screen::Installed => self.installed.len(),
            Screen::Language(l) => self.cat.for_language(l).len(),
            Screen::Licence(id) => text_pages(&self.licence_text(id)).len() * PER_PAGE,
            Screen::Lookup(_) => match &self.lookup {
                Some(LookupResult::Done(s)) => text_pages(s).len() * PER_PAGE,
                _ => PER_PAGE,
            },
            _ => PER_PAGE,
        }
    }

    fn pages(&self) -> usize {
        self.rows().div_ceil(PER_PAGE).max(1)
    }

    fn state_word(&self, e: &Entry) -> &'static str {
        if self.job.as_ref().is_some_and(|j| j.id == e.id) {
            "Downloading"
        } else if let Some(r) = self.record(&e.id) {
            if r.edition != e.edition || r.sha256 != e.sha256 {
                "Update"
            } else {
                "Installed"
            }
        } else {
            ""
        }
    }

    fn list(&self, rows: Vec<ListRow<Msg>>) -> El<Msg> {
        let (range, pages) = page_range(rows.len(), PER_PAGE, self.page);
        let n = range.len();
        let mut col = column(vec![]);
        for (k, r) in rows.into_iter().skip(range.start).take(n).enumerate() {
            col = col.push(if k + 1 == n {
                r.no_divider().el()
            } else {
                r.el()
            });
        }
        let mut body = column(vec![]).flex(1, col.el());
        if pages > 1 {
            body = body.push(
                padding(
                    Insets::xy(MARGIN, 0),
                    pager(self.page.min(pages - 1), pages, Msg::Page(-1), Msg::Page(1)).el(),
                )
                .el(),
            );
        }
        body.el()
    }

    fn footer(&self) -> Option<El<Msg>> {
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, MARGIN, L, MARGIN));
        let mut any = false;
        if let Some(j) = &self.job {
            if !matches!(&self.screen, Screen::Detail(id) if *id == j.id) {
                let name = self
                    .cat
                    .get(&j.id)
                    .map(|e| e.languages())
                    .unwrap_or_default();
                let (ph, d, t) = *j.progress.lock().unwrap();
                col = col.push(
                    list_row(format!("{} {name}", phase_word(ph)))
                        .subtitle(format!("{}%", pct(d, t)))
                        .no_divider()
                        .trailing(Trailing::Chevron)
                        .on_tap(Msg::OpenDict(j.id.clone()))
                        .el(),
                );
                any = true;
            }
        }
        if let Some(n) = &self.notice {
            col = col.push(
                row(vec![])
                    .gap(S)
                    .cross(Cross::Center)
                    .flex(1, label(n.clone(), BODY).lines(4).el())
                    .push(icon_button(Icon::Close, Msg::Dismiss).el())
                    .el(),
            );
            any = true;
        }
        any.then(|| col.el())
    }

    fn view_home(&self) -> El<Msg> {
        let mut rows = Vec::new();
        let ours = self.installed.len();
        let sub = if ours == 0 {
            "None yet".to_string()
        } else {
            format!("{ours} on this device")
        };
        rows.push(
            list_row("Installed")
                .title_style(TITLE)
                .subtitle(sub)
                .leading(icon(hero("check-circle", Icon::Book)).el())
                .trailing(Trailing::Chevron)
                .on_tap(Msg::OpenInstalled),
        );
        for (code, n) in self.cat.languages() {
            let inst = self
                .cat
                .for_language(&code)
                .iter()
                .filter(|e| self.record(&e.id).is_some())
                .count();
            let mut sub = format!("{n} {}", if n == 1 { "dictionary" } else { "dictionaries" });
            if inst > 0 {
                sub += &format!(", {inst} installed");
            }
            rows.push(
                list_row(crate::lang::name(&code))
                    .subtitle(sub)
                    .leading(icon(hero("language", Icon::Book)).el())
                    .trailing(Trailing::Chevron)
                    .on_tap(Msg::OpenLanguage(code)),
            );
        }
        let free = self
            .free
            .map(|f| format!("{} free on this device", fmt_size(f)))
            .unwrap_or_default();
        let top = row(vec![])
            .gap(S)
            .cross(Cross::Center)
            .padding(Insets::new(S, MARGIN, 0, MARGIN))
            .flex(1, label(free, CAPTION).lines(1).el())
            .push(
                quiet(
                    if self.refresh.is_some() {
                        "Checking\u{2026}"
                    } else {
                        "Check for new"
                    },
                    Msg::CheckCatalogue,
                )
                .el(),
            );
        column(vec![top.el()]).flex(1, self.list(rows)).el()
    }

    fn view_installed(&self) -> El<Msg> {
        if self.installed.is_empty() {
            return column(vec![label(
                "No dictionaries yet. Pick a language to download one.",
                BODY.color(INK_2),
            )
            .lines(3)
            .el()])
            .padding(Insets::xy(MARGIN, XXL))
            .el();
        }
        let rows = self
            .installed
            .iter()
            .map(|i| {
                let id = i.id();
                let (title, sub) = match &i.record {
                    Some(r) => {
                        let langs = self
                            .cat
                            .get(&r.id)
                            .map(|e| e.languages())
                            .unwrap_or_else(|| langs_of(&r.from, &r.to));
                        let upd = if install::update_available(r, &self.cat) {
                            ", update available"
                        } else {
                            ""
                        };
                        (
                            r.name.clone(),
                            format!("{langs}, {}{upd}", fmt_size(r.bytes)),
                        )
                    }
                    None => (
                        i.ifos
                            .first()
                            .and_then(|p| p.file_stem())
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or(id.clone()),
                        format!("Added by hand, {}", fmt_size(install::dir_size(&i.dir))),
                    ),
                };
                list_row(title)
                    .subtitle(sub)
                    .trailing(Trailing::Chevron)
                    .on_tap(Msg::OpenDict(id))
            })
            .collect();
        self.list(rows)
    }

    fn view_language(&self, lang: &str) -> El<Msg> {
        let rows = self
            .cat
            .for_language(lang)
            .into_iter()
            .map(|e| {
                let st = self.state_word(e);
                let (title, sub) = if e.monolingual() {
                    (
                        e.name.clone(),
                        format!(
                            "{} words, {}",
                            thousands(e.words),
                            fmt_size(e.installed_size)
                        ),
                    )
                } else {
                    (
                        e.languages(),
                        format!(
                            "{}, {} words, {}",
                            short_source(e),
                            thousands(e.words),
                            fmt_size(e.installed_size)
                        ),
                    )
                };
                let mut r = list_row(title)
                    .subtitle(sub)
                    .on_tap(Msg::OpenDict(e.id.clone()));
                r = if st.is_empty() {
                    r.trailing(Trailing::Chevron)
                } else {
                    r.trailing(Trailing::Text(st.into()))
                };
                r
            })
            .collect();
        self.list(rows)
    }

    fn view_detail(&self, id: &str) -> El<Msg> {
        let e = self.cat.get(id);
        let rec = self.record(id);
        let inst = self.installed_dir(id);
        let mut col = column(vec![]).gap(M).padding(Insets::xy(MARGIN, L));
        let name = e
            .map(|e| e.name.clone())
            .or_else(|| rec.map(|r| r.name.clone()))
            .or_else(|| {
                inst.and_then(|i| i.ifos.first())
                    .and_then(|p| p.file_stem())
                    .map(|s| s.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| id.to_string());
        col = col.push(label(name, HEADLINE).lines(3).el());
        let mut facts: Vec<String> = Vec::new();
        if let Some(e) = e {
            facts.push(format!(
                "{}, {} headwords",
                e.languages(),
                thousands(e.words)
            ));
            if !e.description.is_empty() && e.description != e.source {
                facts.push(e.description.clone());
            }
            facts.push(format!("Source: {}, edition {}", e.source, e.edition));
            facts.push(format!(
                "Download {}, {} on the device",
                fmt_size(e.size),
                fmt_size(e.installed_size)
            ));
            facts.push(format!("Licence: {}", licence_name(&e.licence)));
        } else if let Some(r) = rec {
            facts.push(format!(
                "{}, {} headwords",
                langs_of(&r.from, &r.to),
                thousands(r.words)
            ));
            facts.push(format!(
                "Source: {}, edition {} (no longer in the list)",
                r.source, r.edition
            ));
            facts.push(format!("Licence: {}", licence_name(&r.licence)));
        } else if let Some(i) = inst {
            facts.push(format!("Added by hand in {}", i.dir.display()));
        }
        if let Some(r) = rec {
            facts.push(format!(
                "Installed: edition {}, {}",
                r.edition,
                fmt_size(r.bytes)
            ));
        }
        if let Some(f) = self.free {
            facts.push(format!("Free on this device: {}", fmt_size(f)));
        }
        for f in facts {
            col = col.push(label(f, BODY).lines(3).el());
        }
        let attribution = e
            .map(|e| e.attribution.clone())
            .or_else(|| rec.map(|r| r.attribution.clone()));
        if let Some(a) = attribution {
            col = col.push(label(a, CAPTION).lines(5).el());
        }

        // Progress or actions.
        let running = self.job.as_ref().filter(|j| j.id == id);
        let mut actions = column(vec![]).gap(S);
        if let Some(j) = running {
            let (ph, d, t) = *j.progress.lock().unwrap();
            let p = pct(d, t);
            let what = match ph {
                Phase::Download => format!("Downloading {} of {}", fmt_size(d.min(t)), fmt_size(t)),
                Phase::Unpack => "Unpacking\u{2026}".into(),
                Phase::Check => "Checking\u{2026}".into(),
            };
            actions = actions.push(
                progress(p as f32 / 100.0)
                    .label(format!("{what}  {p}%"))
                    .el(),
            );
            actions = actions.push(secondary("Cancel", Msg::Cancel).el());
        } else {
            let mut btns = row(vec![]).gap(S);
            if let Some(e) = e {
                let need = install::space_needed(&self.paths, e);
                let short = self.free.is_some_and(|f| f < need);
                let upd = rec.is_some_and(|r| install::update_available(r, &self.cat));
                if rec.is_none() || upd {
                    let label_ = if upd {
                        format!("Update ({})", fmt_size(e.size))
                    } else {
                        format!("Download ({})", fmt_size(e.size))
                    };
                    if !short {
                        btns = btns.flex(2, primary(label_, Msg::Download(id.to_string())).el());
                    } else {
                        col = col.push(
                            label(
                                format!(
                                    "Not enough space: needs {}, {} free.",
                                    fmt_size(need),
                                    fmt_size(self.free.unwrap_or(0))
                                ),
                                BODY,
                            )
                            .lines(2)
                            .el(),
                        );
                    }
                }
            }
            if inst.is_some() {
                btns = btns.flex(
                    1,
                    secondary("Try a word", Msg::TryWord(id.to_string())).el(),
                );
            }
            btns = btns.flex(1, secondary("Licence", Msg::Licence(id.to_string())).el());
            if inst.is_some() {
                btns = btns.flex(1, secondary("Remove", Msg::AskRemove(id.to_string())).el());
            }
            actions = actions.push(btns.el());
        }
        col.spacer().push(actions.el()).el()
    }

    /// The licence text: the files installed with the dictionary, else the catalogue's notes.
    fn licence_text(&self, id: &str) -> String {
        let mut s = String::new();
        let e = self.cat.get(id);
        let rec = self.record(id);
        if let Some((lic, url, att)) = e
            .map(|e| (&e.licence, &e.licence_url, &e.attribution))
            .or_else(|| rec.map(|r| (&r.licence, &r.licence_url, &r.attribution)))
        {
            s += &format!("Licence: {}\n{url}\n\n{att}\n", licence_name(lic));
        }
        if let Some(i) = self.installed_dir(id) {
            let mut names: Vec<String> = rec.map(|r| r.docs.clone()).unwrap_or_default();
            if names.is_empty() {
                names = std::fs::read_dir(&i.dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| is_doc_name(n))
                    .collect();
                names.sort();
            }
            for n in names {
                if let Ok(t) = read_text(&i.dir.join(&n), 256 << 10) {
                    s += &format!("\n\u{2014} {n} \u{2014}\n\n{t}\n");
                }
            }
        } else {
            s += "\nThe full licence text and notes are installed with the dictionary, in its folder under \u{201c}dictionaries\u{201d}.\n";
        }
        s
    }

    fn view_text(&self, text: &str, empty: &str) -> El<Msg> {
        let pages = text_pages(text);
        let (range, n) = page_range(pages.len(), 1, self.page);
        let body = pages
            .get(range.start)
            .cloned()
            .unwrap_or_else(|| empty.to_string());
        let mut col = column(vec![]).flex(
            1,
            column(vec![label(body, BODY_SERIF).lines(40).el()])
                .padding(Insets::xy(MARGIN, L))
                .el(),
        );
        if n > 1 {
            col = col.push(
                padding(
                    Insets::xy(MARGIN, 0),
                    pager(self.page.min(n - 1), n, Msg::Page(-1), Msg::Page(1)).el(),
                )
                .el(),
            );
        }
        col.el()
    }

    fn view_lookup(&self) -> El<Msg> {
        let top = row(vec![])
            .gap(S)
            .cross(Cross::Center)
            .padding((S, MARGIN, S, MARGIN))
            .flex(
                1,
                text_field::<Msg>(&self.query, "Type a word")
                    .focused(true)
                    .el(),
            );
        let result = match &self.lookup {
            None => self.view_text("", "Type a word and press Enter."),
            Some(LookupResult::Pending(_)) => self.view_text("", "Looking up\u{2026}"),
            Some(LookupResult::Done(s)) => self.view_text(s, ""),
        };
        let col = column(vec![top.el()]).flex(1, result);
        if self.hw {
            col.el()
        } else {
            col.push(keyboard(self.kb, Msg::Key).enter_label("Look up").el())
                .el()
        }
    }

    fn view_remove(&self, id: &str) -> El<Msg> {
        let name = self
            .record(id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| id.to_string());
        let size = self
            .installed_dir(id)
            .map(|i| fmt_size(install::dir_size(&i.dir)))
            .unwrap_or_default();
        column(vec![
            label(format!("Remove {name}?"), HEADLINE).lines(3).el(),
            label(
                format!("This frees {size}. You can download it again later."),
                BODY,
            )
            .lines(3)
            .el(),
        ])
        .gap(L)
        .padding(Insets::xy(MARGIN, XXL))
        .spacer()
        .push(
            row(vec![])
                .gap(S)
                .flex(1, secondary("Cancel", Msg::Back).el())
                .flex(1, primary("Remove", Msg::Remove(id.to_string())).el())
                .el(),
        )
        .el()
    }

    fn title(&self) -> String {
        match &self.screen {
            Screen::Home => "Dictionaries".into(),
            Screen::Installed => "Installed".into(),
            Screen::Language(l) => crate::lang::name(l).to_string(),
            Screen::Detail(id) => self
                .cat
                .get(id)
                .map(|e| e.languages())
                .unwrap_or_else(|| "Dictionary".into()),
            Screen::Licence(_) => "Licence".into(),
            Screen::Remove(_) => "Remove".into(),
            Screen::Lookup(_) => "Try a word".into(),
        }
    }
}

impl RosieApp for DictApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        let body = match self.screen.clone() {
            Screen::Home => self.view_home(),
            Screen::Installed => self.view_installed(),
            Screen::Language(l) => self.view_language(&l),
            Screen::Detail(id) => self.view_detail(&id),
            Screen::Licence(id) => self.view_text(&self.licence_text(&id), ""),
            Screen::Remove(id) => self.view_remove(&id),
            Screen::Lookup(_) => self.view_lookup(),
        };
        let mut col = column(vec![]);
        if !matches!(self.screen, Screen::Home) {
            col = col.push(
                row(vec![icon_button(Icon::Back, Msg::Back).el()])
                    .padding(Insets::new(0, MARGIN - S, 0, MARGIN - S))
                    .el(),
            );
        }
        col = col.flex(1, body);
        if let Some(f) = self.footer() {
            col = col.push(f);
        }
        app_frame(cx, &self.title(), Msg::Close, col.el())
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        self.handle(msg, Some(cx))
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        match key {
            Key::PageForward => Some(Msg::Page(1)),
            Key::PageBack => Some(Msg::Page(-1)),
            Key::Back => Some(Msg::Back),
            _ => None,
        }
    }

    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        // Text goes into the field while one is open; otherwise navigate as by default.
        if matches!(self.screen, Screen::Lookup(_)) {
            if let Some(k) = key.key_press() {
                return Some(Msg::Key(k));
            }
        }
        if key.down {
            nav_key(key.code, key.mods).and_then(|k| self.key(k, cx))
        } else {
            None
        }
    }

    fn devices_changed(&mut self, keyboards: u8, _pointers: u8, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Keyboards(keyboards))
    }

    fn tick(&mut self, _cx: &mut Ctx) -> Option<Msg> {
        let a = self.poll_job();
        let b = self.poll_refresh();
        let c = self.poll_lookup();
        (a || b || c).then_some(Msg::Poll)
    }

    fn tick_every(&self) -> Option<Duration> {
        (self.job.is_some()
            || self.refresh.is_some()
            || matches!(self.lookup, Some(LookupResult::Pending(_))))
        .then(|| Duration::from_millis(1000))
    }
}

// ---------------------------------------------------------------- helpers

/// A named Heroicon, or `fallback` if this Rosie does not have it.
fn hero(name: &str, fallback: Icon) -> Icon {
    Icon::named(name).unwrap_or(fallback)
}

fn phase_word(p: Phase) -> &'static str {
    match p {
        Phase::Download => "Downloading",
        Phase::Unpack => "Unpacking",
        Phase::Check => "Checking",
    }
}

fn pct(d: u64, t: u64) -> u32 {
    d.min(t).saturating_mul(100).checked_div(t).unwrap_or(0) as u32
}

fn langs_of(from: &str, to: &str) -> String {
    if from == to {
        crate::lang::name(from).to_string()
    } else {
        format!(
            "{} \u{2192} {}",
            crate::lang::name(from),
            crate::lang::name(to)
        )
    }
}

fn short_source(e: &Entry) -> String {
    if e.monolingual() {
        e.name.clone()
    } else if e.description.contains("Wiktionary") {
        "Wiktionary".into()
    } else {
        e.source.clone()
    }
}

/// "45,661"
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn licence_name(spdx: &str) -> String {
    match spdx {
        "CC-BY-SA-4.0" => "Creative Commons BY-SA 4.0".into(),
        "CC-BY-SA-3.0" => "Creative Commons BY-SA 3.0".into(),
        "CC-BY-3.0" => "Creative Commons BY 3.0".into(),
        "CC-BY-4.0" => "Creative Commons BY 4.0".into(),
        "GPL-2.0-or-later" => "GNU GPL 2 or later".into(),
        "GPL-2.0-only" => "GNU GPL 2".into(),
        "GPL-3.0-or-later" => "GNU GPL 3 or later".into(),
        "GPL-3.0-only AND AGPL-3.0-only" => "GNU GPL 3 and GNU AGPL 3".into(),
        "GFDL-1.1-or-later" => "GNU FDL 1.1 or later".into(),
        "WordNet-3.0" => "WordNet 3.0 licence (Princeton)".into(),
        "public-domain" => "Public domain".into(),
        other => other.into(),
    }
}

fn is_doc_name(n: &str) -> bool {
    let l = n.to_lowercase();
    [
        "copying",
        "license",
        "licence",
        "readme",
        "authors",
        "notice",
        "copyright",
        "about",
    ]
    .iter()
    .any(|p| l.starts_with(p))
}

fn read_text(p: &Path, max: u64) -> io::Result<String> {
    use std::io::Read;
    let mut v = Vec::new();
    std::fs::File::open(p)?.take(max).read_to_end(&mut v)?;
    Ok(String::from_utf8_lossy(&v).into_owned())
}

/// Splits text into pages of about `TEXT_PAGE` characters at line ends or blanks.
pub fn text_pages(s: &str) -> Vec<String> {
    let mut pages = Vec::new();
    let mut cur = String::new();
    let mut lines = 0;
    for line in s.lines() {
        let mut rest = line;
        loop {
            let room = TEXT_PAGE.saturating_sub(cur.chars().count());
            if rest.chars().count() <= room && lines < 26 {
                cur.push_str(rest);
                cur.push('\n');
                lines += 1 + rest.chars().count() / 60;
                break;
            }
            if room < 40 || lines >= 26 {
                pages.push(std::mem::take(&mut cur).trim_end().to_string());
                lines = 0;
                continue;
            }
            let cut: usize = rest
                .char_indices()
                .take_while(|(i, _)| rest[..*i].chars().count() < room)
                .filter(|(_, c)| *c == ' ')
                .map(|(i, _)| i)
                .last()
                .unwrap_or_else(|| {
                    rest.char_indices()
                        .nth(room)
                        .map(|(i, _)| i)
                        .unwrap_or(rest.len())
                });
            let cut = if cut == 0 {
                rest.char_indices()
                    .nth(room)
                    .map(|(i, _)| i)
                    .unwrap_or(rest.len())
            } else {
                cut
            };
            cur.push_str(&rest[..cut]);
            pages.push(std::mem::take(&mut cur).trim_end().to_string());
            lines = 0;
            rest = rest[cut..].trim_start();
            if rest.is_empty() {
                break;
            }
        }
    }
    if !cur.trim().is_empty() {
        pages.push(cur.trim_end().to_string());
    }
    pages
}

/// The text shown for a test lookup (runs on a worker thread).
pub fn lookup_text(ifo: &Path, word: &str) -> String {
    let d = match rosie_dict::Dictionary::open(ifo) {
        Ok(d) => d,
        Err(e) => return format!("The dictionary could not be opened ({e})."),
    };
    match d.define(word) {
        Ok(Some(def)) => {
            let mut s = String::new();
            for e in &def.entries {
                if !s.is_empty() {
                    s.push_str("\n\n");
                }
                s.push_str(&e.headword);
                s.push('\n');
                s.push_str(&e.text);
            }
            s
        }
        Ok(None) => format!("No entry for \u{201c}{word}\u{201d}."),
        Err(e) => format!("The dictionary could not be read ({e})."),
    }
}

/// The built-in catalogue, or a newer signed one saved by an earlier refresh.
pub fn load_catalogue(data: &Path) -> Catalogue {
    let builtin = Catalogue::builtin();
    let j = data.join(refresh::CAT_NAME);
    let s = data.join(format!("{}.minisig", refresh::CAT_NAME));
    if j.exists() && rosie_update::verify_file(&j, &s, rosie_update::RELEASE_PUBLIC_KEY).is_ok() {
        if let Some(c) = std::fs::read(&j)
            .ok()
            .and_then(|b| Catalogue::parse(&b).ok())
        {
            if c.version > builtin.version {
                return c;
            }
        }
    }
    builtin
}

/// Fetches the signed catalogue; `Ok(Some)` when it is newer than `current` (it is then
/// saved with its signature in `data`), `Ok(None)` when not newer or not published.
pub fn refresh_catalogue(
    t: &dyn Transport,
    base: &str,
    data: &Path,
    current: u32,
) -> Result<Option<Catalogue>, String> {
    refresh_catalogue_with_key(t, base, data, current, rosie_update::RELEASE_PUBLIC_KEY)
}

pub fn refresh_catalogue_with_key(
    t: &dyn Transport,
    base: &str,
    data: &Path,
    current: u32,
    key: &str,
) -> Result<Option<Catalogue>, String> {
    let scratch = data.join("refresh");
    let _ = std::fs::create_dir_all(&scratch);
    let r = refresh::fetch_signed(t, base, refresh::CAT_NAME, key, CAT_MAX, &scratch);
    let bytes = match r {
        Ok(b) => b,
        Err(refresh::RefreshError::NotPublished) => return Ok(None),
        Err(e) => return Err(e.message()),
    };
    let c = Catalogue::parse(&bytes)
        .map_err(|_| "The new list is not valid, so it was not used.".to_string())?;
    if c.version <= current {
        return Ok(None);
    }
    // Keep it with its signature so the next start can verify it again (fetch_signed
    // leaves nothing behind): fetch the small .minisig once more and check the saved pair.
    let sig_name = format!("{}.minisig", refresh::CAT_NAME);
    if let Ok(r) = t.get(&format!("{}/{sig_name}", base.trim_end_matches('/')), 0) {
        let mut sig = Vec::new();
        if r.status == 200
            && std::io::Read::read_to_end(&mut std::io::Read::take(r.body, 64 << 10), &mut sig)
                .is_ok()
        {
            let (j, s) = (data.join(refresh::CAT_NAME), data.join(&sig_name));
            let saved = std::fs::write(&j, &bytes)
                .and_then(|_| std::fs::write(&s, &sig))
                .is_ok();
            if !saved || rosie_update::verify_file(&j, &s, key).is_err() {
                let _ = std::fs::remove_file(&j);
                let _ = std::fs::remove_file(&s);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    Ok(Some(c))
}

#[cfg(test)]
mod tests;
