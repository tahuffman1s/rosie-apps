//! The screen: Rosie's status bar, a bar with the address, the page, and a line under it.

use crate::address;
use crate::bookmarks::Bookmarks;
use crate::engine::{Engine, Heard, Start};
use crate::page::{Changed, Page};
use crate::paper::{Paper, Sheet, TILE};
use crate::screen::Screen;
use crate::settings::{Settings, SCALES};
use crate::unpack::{self, Done};
use rosie_app::rosie_platform::{sim, Key, WifiState};
use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::gesture::Dir;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::rosie_ui::Rect;
use rosie_app::ui::app_status_bar;
use rosie_app::{app_frame, AppEnv, Ctx, Flow, Icon, RosieApp, TypedKey};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const W: u32 = 825;
const H: u32 = 1200;
const BAR_H: u32 = 72;
const FOOT_H: u32 = 38;
const TOP: i32 = (STATUS_H + BAR_H) as i32;
/// The page, and the page above Rosie's keyboard.
const PAGE_H: u32 = H - STATUS_H - BAR_H - FOOT_H;
const SMALL_H: u32 = (H - STATUS_H - BAR_H - KEYBOARD_H) / TILE * TILE;
const _: () = assert!(W.is_multiple_of(TILE) && PAGE_H.is_multiple_of(TILE));
/// A swipe down that begins above this opens Rosie's quick settings. The app sees it too.
const QUICK_EDGE: i32 = 120;
/// What a page turn leaves standing, CSS pixels: a line cut by the edge is whole on the next.
const OVERLAP: f64 = 36.0;

/// How often the engine is looked at: while something happens, and while nothing does.
const BUSY: Duration = Duration::from_millis(30);
const IDLE: Duration = Duration::from_millis(200);
/// While a page is loading it changes all the time; the panel gets a picture this often.
const LOADING_EVERY: Duration = Duration::from_millis(700);
/// How long the spot under a finger stays dark, and how often Wi-Fi is asked for while a
/// page waits for it.
const SPOT: Duration = Duration::from_millis(250);
const WIFI_EVERY: Duration = Duration::from_secs(3);

pub const BLOCKED: &str = include_str!("../../blocked-hosts.txt");

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Close,
    Back,
    Forward,
    Reload,
    Menu,
    Leave,
    Home,
    Edit,
    Key(KeyPress),
    Cursor(usize),
    Open(String),
    Page(i32, i32),
    Turn(i32),
    Side(i32),
    Star,
    Scale(usize),
    Block,
    Forget,
    Download,
    Answer(bool),
    Restart,
    Redraw(Change),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Start,
    Page,
    Address,
    Menu,
}

/// The engine as the screen sees it.
enum State {
    Unpacking(Done, Receiver<Result<(), String>>),
    Running(Engine),
    /// It could not start, or it ended.
    Gone(String),
    /// Tests: messages go nowhere.
    None,
}

pub struct Browser {
    env: AppEnv,
    version: String,
    state: State,
    pub page: Page,
    screen: Option<Screen>,
    pub paper: Rc<Paper>,
    sheet: Option<Sheet>,
    /// The rows the last finger came down in.
    finger: Rc<Cell<i32>>,
    settings: Settings,
    bookmarks: Bookmarks,
    pub view: View,
    back_to: View,
    pub text: String,
    cursor: usize,
    keyboard: KeyboardState,
    hardware: bool,
    notice: Option<String>,
    /// When the last picture was taken from the engine, or the last news shown.
    shown_at: Instant,
    turned: bool,
    spot_until: Option<Instant>,
    wifi_at: Instant,
    /// The time in the status bar.
    time: String,
    started: Instant,
    /// The simulator's clock: ticks, in ms.
    ticked: u64,
    busy_until: Instant,
    place_at: Option<Instant>,
}

impl Browser {
    /// As Rosie starts it.
    pub fn start(env: &AppEnv) -> Browser {
        let mut b = Browser::new(env);
        b.launch();
        // Rosie opens a link with the app chosen for it (Settings, Default apps).
        if let Some(url) = std::env::var("ROSIE_OPEN")
            .ok()
            .and_then(|t| address::from_rosie(&t))
        {
            b.open(&url);
        }
        b
    }

    /// Without an engine.
    pub fn new(env: &AppEnv) -> Browser {
        if let Err(e) = std::fs::create_dir_all(&env.data) {
            eprintln!("chromium: {}: {e}", env.data.display());
        }
        let settings = Settings::load(&env.data);
        let version = std::fs::read_to_string(env.dir.join("chromium-version"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let page = Page::new(css(settings.scale, PAGE_H), &downloads(env), &version);
        Browser {
            env: env.clone(),
            version,
            state: State::None,
            page,
            screen: None,
            paper: Paper::new(W, H),
            sheet: None,
            finger: Rc::default(),
            bookmarks: Bookmarks::load(&env.data),
            settings,
            view: View::Start,
            back_to: View::Start,
            text: String::new(),
            cursor: 0,
            keyboard: KeyboardState::default(),
            hardware: false,
            notice: None,
            shown_at: Instant::now(),
            turned: false,
            spot_until: None,
            wifi_at: Instant::now(),
            time: String::new(),
            started: Instant::now(),
            ticked: 0,
            busy_until: Instant::now(),
            place_at: None,
        }
    }

    /// The engine's folder: the app's, or one named for trying things on a computer.
    fn engine_dir(&self) -> PathBuf {
        std::env::var_os("EROS_CHROMIUM_ENGINE")
            .map_or_else(|| self.env.dir.join(unpack::ENGINE), PathBuf::from)
    }

    fn launch(&mut self) {
        // The old one leaves before the new one opens the same profile.
        self.state = State::None;
        self.page = Page::new(
            css(self.settings.scale, PAGE_H),
            &downloads(&self.env),
            &self.version,
        );
        if unpack::needed(&self.env.dir) {
            let (tx, rx) = channel();
            let (dir, done) = (self.env.dir.clone(), Done::default());
            let count = done.clone();
            std::thread::spawn(move || {
                let _ = tx.send(
                    unpack::unpack(&dir, &count)
                        .map(|_| ())
                        .map_err(|e| format!("Chromium could not be unpacked: {e}")),
                );
            });
            self.state = State::Unpacking(done, rx);
            return;
        }
        self.state = match self.run_engine() {
            Ok(e) => State::Running(e),
            Err(e) => State::Gone(format!("Chromium could not be started: {e}")),
        };
    }

    fn run_engine(&mut self) -> std::io::Result<Engine> {
        let _ = std::fs::create_dir_all(downloads(&self.env));
        self.screen = None;
        let path = PathBuf::from(format!("/dev/shm/eros-chromium-{}", std::process::id()));
        let screen = Screen::create(&path, W, PAGE_H)?;
        let engine = Engine::start(&Start {
            engine: &self.engine_dir(),
            data: &self.env.data,
            screen: screen.path(),
            size: css(self.settings.scale, PAGE_H),
            settings: &self.settings,
            blocked: BLOCKED,
            version: &self.version,
        })?;
        self.screen = Some(screen);
        Ok(engine)
    }

    /// Start the engine again, with the page that is open.
    fn relaunch(&mut self) {
        let url = std::mem::take(&mut self.page.url);
        self.launch();
        if !url.is_empty() {
            self.page.open(&url);
        }
    }

    fn open(&mut self, url: &str) {
        self.page.open(url);
        self.view = View::Page;
        self.notice = None;
        self.wake();
    }

    /// Something was asked of the engine: look at it often for a while.
    fn wake(&mut self) {
        self.busy_until = Instant::now() + Duration::from_secs(2);
        self.flush();
    }

    fn flush(&mut self) {
        let out = self.page.take_out();
        if let State::Running(e) = &mut self.state {
            for m in out {
                e.send(&m);
            }
        }
    }

    /// Rosie's keyboard is wanted on the page.
    fn typing(&self) -> bool {
        self.view == View::Page && self.page.editing && !self.hardware
    }

    fn fit(&mut self) {
        let h = if self.typing() { SMALL_H } else { PAGE_H };
        let (w, h) = css(self.settings.scale, h);
        self.page.resize(w, h);
        self.wake();
    }

    fn scale(&self) -> f64 {
        self.settings.scale as f64 / 100.0
    }

    fn page_rect(&self) -> Rect {
        Rect::new(0, TOP, W, if self.typing() { SMALL_H } else { PAGE_H })
    }

    /// The page is what is on the screen, and not a message in its place.
    fn page_shows(&self) -> bool {
        self.view == View::Page
            && self.page.error.is_none()
            && !self.page.crashed
            && self.page.dialog.is_none()
            && matches!(self.state, State::Running(_) | State::None)
    }

    fn turn(&mut self, by: i32) {
        let (_, h) = css(self.settings.scale, self.page_rect().h);
        self.page.scroll(0.0, by as f64 * (h as f64 - OVERLAP));
        self.turned = true;
        self.place_at = Some(Instant::now() + Duration::from_millis(400));
        self.wake();
    }

    /// The engine's news. What to draw again, if anything.
    fn listen(&mut self) -> Option<Change> {
        let mut c = Changed::default();
        let mut end = None;
        match &mut self.state {
            State::Unpacking(done, rx) => {
                let _ = done;
                return match rx.try_recv() {
                    Ok(Ok(())) => {
                        // What was asked for meanwhile is kept by the page.
                        let url = self.page.url.clone();
                        self.launch();
                        if !url.is_empty() {
                            self.page.open(&url);
                        }
                        self.wake();
                        Some(Change::Screen)
                    }
                    Ok(Err(e)) => {
                        self.state = State::Gone(e);
                        Some(Change::Screen)
                    }
                    Err(_) if self.shown_at.elapsed() > Duration::from_secs(1) => {
                        self.shown_at = Instant::now();
                        Some(Change::Status)
                    }
                    Err(_) => None,
                };
            }
            State::Running(e) => loop {
                match e.hear() {
                    Heard::Message(m) => {
                        let n = self.page.heard(&m);
                        c = Changed {
                            bars: c.bars || n.bars,
                            field: c.field || n.field,
                            dialog: c.dialog || n.dialog,
                        };
                        for m in self.page.take_out() {
                            e.send(&m);
                        }
                    }
                    Heard::End => {
                        end = Some(
                            "Chromium has stopped. It may have run out of memory.".to_string(),
                        );
                        break;
                    }
                    Heard::Nothing => break,
                }
            },
            State::Gone(_) | State::None => {}
        }
        if let Some(e) = end {
            self.state = State::Gone(e);
            return Some(Change::Screen);
        }
        if c.field {
            self.fit();
        }
        if self.view == View::Menu {
            return None;
        }
        if c.dialog || (c.field && self.view == View::Page) {
            Some(Change::Screen)
        } else if c.bars && self.view != View::Address {
            Some(Change::Content)
        } else {
            None
        }
    }

    /// The simulator's time runs with its script; a real engine needs real time.
    fn scripted(&self) -> bool {
        self.env.platform == "sim" && std::env::var_os("EROS_CHROMIUM_REAL_TIME").is_none()
    }

    fn now_ms(&self) -> u64 {
        if self.scripted() {
            self.ticked
        } else {
            self.started.elapsed().as_millis() as u64
        }
    }

    /// Tests: the engine drew this.
    #[doc(hidden)]
    pub fn drew(&mut self, screen: Screen) {
        self.screen = Some(screen);
    }

    /// The page's place on the screen for the view that is shown next.
    fn make_room(&mut self) {
        let at = self.page_shows().then(|| self.page_rect());
        self.paper.set_hole(at);
        if self.sheet.as_ref().map(Sheet::at) != at {
            self.sheet = at.map(|r| Sheet::new(&self.paper, r));
            if let (Some(sheet), Some(s)) = (&mut self.sheet, &self.screen) {
                sheet.picture(&s.pixels, s.width as usize);
            }
        }
    }

    /// Take the engine's picture and send what is due of the page. `true`: more to come.
    fn show_page(&mut self, cx: &mut Ctx) -> bool {
        // A page that is loading changes all the time, and what moved a little moves again.
        let due = self.turned || !self.page.loading || self.shown_at.elapsed() >= LOADING_EVERY;
        if let (true, Some(s)) = (due, &mut self.screen) {
            if s.look() {
                self.shown_at = Instant::now();
                self.turned = false;
                if let Some(sheet) = &mut self.sheet {
                    sheet.picture(&s.pixels, s.width as usize);
                }
            }
        }
        let now = self.now_ms();
        let Some(sheet) = &mut self.sheet else {
            return false;
        };
        if self.spot_until.is_some_and(|t| Instant::now() >= t) {
            self.spot_until = None;
            sheet.touch(None);
        }
        sheet.flush(now, cx)
    }

    /// A page that found no connection is tried again when there is one: Wi-Fi is
    /// switched on in Rosie's quick settings, over this app.
    fn wifi_is_back(&mut self, cx: &mut Ctx) -> bool {
        const OFFLINE: [&str; 3] = [
            "ERR_INTERNET_DISCONNECTED",
            "ERR_NAME_NOT_RESOLVED",
            "ERR_ADDRESS_UNREACHABLE",
        ];
        let offline = self
            .page
            .error
            .as_deref()
            .is_some_and(|e| OFFLINE.iter().any(|o| e.ends_with(o)));
        if self.view != View::Page
            || !offline
            || cx.wifi_connected() != Some(false)
            || self.wifi_at.elapsed() < WIFI_EVERY
        {
            return false;
        }
        self.wifi_at = Instant::now();
        cx.platform_mut()
            .wifi
            .as_mut()
            .is_some_and(|w| w.status().is_ok_and(|s| s.state == WifiState::Connected))
    }

    // ---------------------------------------------------------------- views

    fn bar(&self) -> El<Msg> {
        let go = |by: i32, icon, m| {
            icon_button(icon, m)
                .enabled(self.view == View::Page && self.page.can_go(by))
                .el()
        };
        let shown = match self.view {
            View::Page => address::host(&self.page.url),
            _ => "",
        };
        let busy = self.view == View::Page && self.page.loading;
        let reload = icon_button(
            Icon::Hero(if busy { "x-mark" } else { "arrow-path" }),
            Msg::Reload,
        )
        .enabled(self.view == View::Page);
        row(vec![
            go(-1, Icon::Hero("arrow-left"), Msg::Back),
            go(1, Icon::Hero("arrow-right"), Msg::Forward),
        ])
        .flex(
            1,
            text_field(shown, "Search or type an address")
                .on_tap(Msg::Edit)
                .el(),
        )
        .push(reload.el())
        .push(icon_button(Icon::Hero("ellipsis-vertical"), Msg::Menu).el())
        .push(icon_button(Icon::Close, Msg::Close).el())
        .gap(S)
        .padding(Insets::xy(M, 0))
        .cross(Cross::Center)
        .el()
    }

    fn foot(&self) -> El<Msg> {
        let (left, tap) = match (&self.notice, &self.page.download) {
            (Some(n), _) => (n.clone(), None),
            (None, Some(d)) if d.failed => {
                (format!("{} was not saved", d.name), Some(Msg::Download))
            }
            (None, Some(d)) if d.path.is_some() => (
                format!("{} is saved. Tap here to open it", d.name),
                Some(Msg::Download),
            ),
            (None, Some(d)) => (
                format!(
                    "Saving {} {}",
                    d.name,
                    d.per_cent.map_or(String::new(), |p| format!("{p} %"))
                ),
                None,
            ),
            _ if self.view == View::Page && self.page.loading => ("Loading".into(), None),
            _ if self.view == View::Page => (self.page.title.clone(), None),
            _ => (String::new(), None),
        };
        let right = match self.page.place {
            Some((top, view, all))
                if self.view == View::Page && view > OVERLAP && all > view + 1.0 =>
            {
                let step = view - OVERLAP;
                let pages = ((all - OVERLAP) / step).ceil().max(1.0);
                let at = if top + view >= all - 1.0 {
                    pages
                } else {
                    (top / step).round() + 1.0
                };
                format!("{} / {}", at.min(pages), pages)
            }
            _ => String::new(),
        };
        let line = row(vec![])
            .flex(1, label(left, CAPTION).lines(1).el())
            .push(label(right, CAPTION).el())
            .gap(M)
            .padding(Insets::xy(L, 0))
            .cross(Cross::Center)
            .el();
        match tap {
            Some(m) => tappable(line, m).el(),
            None => line,
        }
    }

    fn message(&self, title: &str, text: String, buttons: Vec<El<Msg>>) -> El<Msg> {
        let mut c = column(vec![label(title, HEADLINE).el(), label(text, BODY).el()])
            .gap(L)
            .padding(Insets::xy(MARGIN, XXL));
        for b in buttons {
            c = c.push(b);
        }
        c.el()
    }

    fn middle(&self) -> El<Msg> {
        match &self.state {
            State::Unpacking(done, _) => {
                let bar = progress(done.per_mille() as f32 / 1000.0).el();
                return self.message(
                    "Getting ready",
                    "Chromium is being unpacked. This happens once after an install or an update."
                        .into(),
                    vec![bar],
                );
            }
            State::Gone(why) => {
                return self.message(
                    "Chromium is not running",
                    why.clone(),
                    vec![primary("Start it again", Msg::Restart).el()],
                );
            }
            _ => {}
        }
        if self.view == View::Start {
            return self.start_page();
        }
        if let Some(d) = &self.page.dialog {
            let ok = primary("OK", Msg::Answer(true)).el();
            let buttons = if d.kind == "alert" {
                vec![ok]
            } else {
                vec![ok, secondary("Cancel", Msg::Answer(false)).el()]
            };
            return self.message(
                &format!("{} says", address::host(&self.page.url)),
                d.text.clone(),
                buttons,
            );
        }
        let again = || vec![primary("Try again", Msg::Reload).el()];
        if self.page.crashed {
            return self.message(
                "This page stopped",
                "It may need more memory than the reader has.".into(),
                again(),
            );
        }
        if let Some(e) = &self.page.error {
            return self.message("This page did not open", explain(e), again());
        }
        PageView(Rect::new(0, 0, 0, 0)).el()
    }

    fn start_page(&self) -> El<Msg> {
        if self.bookmarks.list.is_empty() {
            return self.message("Chromium", "Tap the line above to search or to type an address. Pages you keep (in the menu) are listed here.".into(), vec![]);
        }
        let rows = self.bookmarks.list.iter().take(13).map(|b| {
            let r = list_row(b.title.clone()).subtitle(address::host(&b.url).to_string());
            r.on_tap(Msg::Open(b.url.clone())).el()
        });
        column(rows.collect()).el()
    }

    fn menu(&self, cx: &Ctx) -> El<Msg> {
        let mut rows: Vec<El<Msg>> = Vec::new();
        if self.back_to == View::Page {
            let kept = self.bookmarks.has(&self.page.url);
            rows.push(
                list_row(if kept {
                    "Remove the bookmark"
                } else {
                    "Keep this page as a bookmark"
                })
                .subtitle(self.page.url.clone())
                .on_tap(Msg::Star)
                .el(),
            );
        }
        rows.push(
            list_row("Bookmarks")
                .subtitle("The start page")
                .on_tap(Msg::Home)
                .el(),
        );
        rows.push(
            list_row("Skip ads and trackers")
                .subtitle("Does not load from large advertising networks")
                .trailing(Trailing::El(toggle(self.settings.block, Msg::Block).el()))
                .on_tap(Msg::Block)
                .el(),
        );
        rows.push(
            list_row("Forget everything")
                .subtitle("Cookies, log-ins and saved pages; not the bookmarks")
                .on_tap(Msg::Forget)
                .el(),
        );
        let now = SCALES
            .iter()
            .position(|&s| s == self.settings.scale)
            .unwrap_or(1);
        let sizes = segmented(
            SCALES.iter().map(|s| format!("{s} %")).collect(),
            now,
            Msg::Scale,
        );
        rows.push(
            column(vec![label("Size of pages", BODY).el(), sizes.el()])
                .gap(M)
                .padding(Insets::xy(MARGIN, L))
                .el(),
        );
        rows.push(
            padding(
                Insets::xy(MARGIN, 0),
                label(format!("Chromium {}", self.version), CAPTION).el(),
            )
            .el(),
        );
        app_frame(cx, "Browser", Msg::Leave, column(rows).el())
    }

    fn address_view(&self, cx: &Ctx) -> El<Msg> {
        let field = text_field(&self.text, "Search or type an address")
            .focused(true)
            .cursor(self.cursor)
            .on_tap_at(Msg::Cursor)
            .trailing_icon(Icon::Close, Msg::Leave);
        let mut c = column(vec![])
            .fixed(STATUS_H, app_status_bar(cx).el())
            .fixed(BAR_H, padding(Insets::xy(M, 4), field.el()).el());
        // Kept pages that match what is typed.
        let find = self.text.to_lowercase();
        let rows = self
            .bookmarks
            .list
            .iter()
            .filter(|b| b.title.to_lowercase().contains(&find) || b.url.contains(&find))
            .take(6);
        let rows = rows.map(|b| {
            list_row(b.title.clone())
                .subtitle(address::host(&b.url).to_string())
                .on_tap(Msg::Open(b.url.clone()))
                .el()
        });
        c = c.flex(1, column(rows.collect()).el());
        if !self.hardware {
            c = c.push(
                keyboard(self.keyboard, Msg::Key)
                    .enter_label("Go")
                    .cursor_keys(true)
                    .el(),
            );
        }
        c.el()
    }

    fn typed_in_address(&mut self, k: KeyPress) -> Flow {
        match self.keyboard.apply_at(k, &mut self.text, &mut self.cursor) {
            Some(KeyPress::Enter) => match address::resolve(&self.text) {
                Some(url) => {
                    self.open(&url);
                    Flow::Redraw(Change::Screen)
                }
                None => Flow::Stay,
            },
            Some(KeyPress::Hide) => self.leave(),
            _ => Flow::Redraw(Change::Typing),
        }
    }

    fn leave(&mut self) -> Flow {
        self.view = self.back_to;
        Flow::Redraw(Change::Screen)
    }

    /// A key for the page, from Rosie's keyboard or a USB one.
    fn typed_in_page(&mut self, k: KeyPress) -> Flow {
        match k {
            KeyPress::Backspace => self.page.press("Backspace"),
            KeyPress::Enter => self.page.press("Enter"),
            KeyPress::Left => self.page.press("ArrowLeft"),
            KeyPress::Right => self.page.press("ArrowRight"),
            KeyPress::Hide => {
                self.page.leave_field();
                self.fit();
                return Flow::Redraw(Change::Screen);
            }
            k => {
                // Shift and the symbol pages are the keyboard's business: ask it what was typed.
                let (mut s, mut at) = (String::new(), 0);
                self.keyboard.apply_at(k, &mut s, &mut at);
                if s.is_empty() {
                    return Flow::Redraw(Change::Typing);
                }
                self.page.type_text(&s);
            }
        }
        self.wake();
        Flow::Stay
    }
}

fn downloads(env: &AppEnv) -> String {
    env.books.join("Downloads").to_string_lossy().into_owned()
}

/// `W` x `h` of the panel in CSS pixels.
fn css(scale: u32, h: u32) -> (u32, u32) {
    (W * 100 / scale, h * 100 / scale)
}

fn explain(e: &str) -> String {
    let why = match e.trim_start_matches("net::") {
        "ERR_INTERNET_DISCONNECTED" | "ERR_NETWORK_CHANGED" => {
            "There is no connection. Swipe down from the top to switch on Wi-Fi."
        }
        "ERR_NAME_NOT_RESOLVED" => {
            "There is no such site, or there is no connection (swipe down from the top for Wi-Fi)."
        }
        "ERR_CONNECTION_REFUSED" | "ERR_CONNECTION_RESET" | "ERR_CONNECTION_CLOSED" => {
            "The site did not accept the connection."
        }
        "ERR_CONNECTION_TIMED_OUT" | "ERR_TIMED_OUT" => "The site did not answer in time.",
        "ERR_CERT_DATE_INVALID" => {
            "The site's certificate is not valid today. Is the reader's clock right?"
        }
        s if s.starts_with("ERR_CERT") => {
            "The site could not prove that it is the one it says it is, so it was not opened."
        }
        _ => return e.to_string(),
    };
    format!("{why}\n\n{e}")
}

impl RosieApp for Browser {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        self.make_room();
        self.time = cx.time_text();
        let child = match self.view {
            View::Menu => self.menu(cx),
            View::Address => self.address_view(cx),
            _ => {
                let c = column(vec![])
                    .fixed(STATUS_H, app_status_bar(cx).el())
                    .fixed(BAR_H, self.bar())
                    .flex(1, self.middle());
                if self.typing() && self.page_shows() {
                    c.push(keyboard(self.keyboard, Msg::Key).cursor_keys(true).el())
                        .el()
                } else {
                    c.fixed(FOOT_H, self.foot()).el()
                }
            }
        };
        Whole {
            child,
            finger: self.finger.clone(),
        }
        .el()
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        let screen = Flow::Redraw(Change::Screen);
        match msg {
            Msg::Close => return Flow::Exit(0),
            Msg::Redraw(change) => return Flow::Redraw(change),
            Msg::Back => self.page.go(-1),
            Msg::Forward => self.page.go(1),
            Msg::Reload if self.page.loading => self.page.stop(),
            Msg::Reload => self.page.reload(),
            Msg::Menu => {
                self.back_to = self.view;
                self.view = View::Menu;
                return screen;
            }
            Msg::Leave => return self.leave(),
            Msg::Home => {
                self.view = View::Start;
                return screen;
            }
            Msg::Edit => {
                self.back_to = self.view;
                self.view = View::Address;
                self.text.clear();
                self.cursor = 0;
                self.keyboard = KeyboardState::default();
                return screen;
            }
            Msg::Key(k) if self.view == View::Address => return self.typed_in_address(k),
            Msg::Key(k) => return self.typed_in_page(k),
            Msg::Cursor(i) => {
                self.cursor = i;
                return Flow::Redraw(Change::Typing);
            }
            Msg::Open(url) => {
                self.open(&url);
                return screen;
            }
            Msg::Page(x, y) => {
                let s = self.scale();
                self.page.tap(x as f64 / s, y as f64 / s);
                if let Some(sheet) = &mut self.sheet {
                    let at = sheet.at();
                    sheet.touch(Some(
                        Rect::new(at.x + x - 14, at.y + y - 14, 28, 28).intersect(&at),
                    ));
                    self.spot_until = Some(Instant::now() + SPOT);
                }
                self.wake();
                return Flow::Stay;
            }
            Msg::Turn(by) => {
                self.turn(by);
                return Flow::Stay;
            }
            Msg::Side(by) => {
                self.page
                    .scroll(by as f64 * W as f64 / self.scale() * 0.8, 0.0);
                self.wake();
                return Flow::Stay;
            }
            Msg::Star => {
                self.bookmarks.toggle(&self.page.url, &self.page.title);
                return Flow::Redraw(Change::Content);
            }
            Msg::Scale(i) => {
                if SCALES[i] == self.settings.scale {
                    return Flow::Stay;
                }
                self.settings.scale = SCALES[i];
                self.settings.save();
                self.relaunch();
            }
            Msg::Block => {
                self.settings.block = !self.settings.block;
                self.settings.save();
                self.relaunch();
            }
            Msg::Forget => {
                // The engine leaves first: it would write its cookies once more.
                self.state = State::None;
                for dir in ["profile", "cache"] {
                    match std::fs::remove_dir_all(self.env.data.join(dir)) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                            eprintln!("chromium: {dir}: {e}")
                        }
                        _ => {}
                    }
                }
                self.launch();
                self.view = View::Start;
                self.notice = Some("Cookies, log-ins and saved pages are gone".into());
                self.wake();
                return screen;
            }
            Msg::Download => {
                if let Some(path) = self.page.download.take().and_then(|d| d.path) {
                    return cx.open_in_reader(path);
                }
            }
            Msg::Answer(yes) => {
                let text = self
                    .page
                    .dialog
                    .as_ref()
                    .map(|d| d.default.clone())
                    .unwrap_or_default();
                self.page.answer(yes, &text);
                self.wake();
                return screen;
            }
            Msg::Restart => {
                self.relaunch();
                self.wake();
                return screen;
            }
        }
        self.wake();
        Flow::Redraw(Change::Content)
    }

    fn key(&mut self, key: Key, _: &mut Ctx) -> Option<Msg> {
        match (key, self.view) {
            (Key::PageForward, View::Page) => Some(Msg::Turn(1)),
            (Key::PageBack, View::Page) => Some(Msg::Turn(-1)),
            (Key::Back, View::Menu | View::Address) => Some(Msg::Leave),
            (Key::Back, View::Page) => Some(if self.page.can_go(-1) {
                Msg::Back
            } else {
                Msg::Home
            }),
            (Key::Back, View::Start) => Some(Msg::Close),
            (Key::Menu, View::Menu) => Some(Msg::Leave),
            (Key::Menu, _) => Some(Msg::Menu),
            _ => None,
        }
    }

    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        if !key.down {
            return None;
        }
        // Ctrl+L, as everywhere.
        if key.mods.ctrl && key.code == 38 {
            return Some(Msg::Edit);
        }
        if self.view == View::Address || (self.view == View::Page && self.page.editing) {
            if let Some(k) = key.key_press() {
                return Some(Msg::Key(k));
            }
            let name = match key.code {
                15 => "Tab",
                102 => "Home",
                103 => "ArrowUp",
                107 => "End",
                108 => "ArrowDown",
                111 => "Delete",
                _ => "",
            };
            if self.view == View::Page && !name.is_empty() {
                self.page.press(name);
                self.wake();
                return None;
            }
        }
        rosie_app::rosie_platform::nav_key(key.code, key.mods).and_then(|k| self.key(k, cx))
    }

    fn devices_changed(&mut self, keyboards: u8, _: u8, _: &mut Ctx) -> Option<Msg> {
        let had = std::mem::replace(&mut self.hardware, keyboards > 0);
        (had != self.hardware).then(|| {
            self.fit();
            Msg::Redraw(Change::Screen)
        })
    }

    fn swipe(&mut self, dir: Dir, _: &mut Ctx) -> Option<Msg> {
        // That one opened Rosie's quick settings: the page under them stays where it is.
        let quick = dir == Dir::Down && self.finger.get() < QUICK_EDGE;
        if !self.page_shows() || quick {
            return None;
        }
        Some(match dir {
            Dir::Up => Msg::Turn(1),
            Dir::Down => Msg::Turn(-1),
            Dir::Left => Msg::Side(1),
            Dir::Right => Msg::Side(-1),
        })
    }

    fn tick_every(&self) -> Option<Duration> {
        if self.env.platform == "sim" && !self.scripted() {
            // Always the same, or the script's `wait` would not take as long as it says.
            return Some(BUSY);
        }
        let busy = self.page.loading
            || Instant::now() < self.busy_until
            || matches!(self.state, State::Unpacking(..));
        Some(if busy { BUSY } else { IDLE })
    }

    fn tick(&mut self, cx: &mut Ctx) -> Option<Msg> {
        let every = self.tick_every().unwrap_or(IDLE);
        self.ticked += every.as_millis() as u64;
        if self.env.platform == "sim" && !self.scripted() {
            std::thread::sleep(every);
        }
        let change = self.listen();
        if self.place_at.is_some_and(|t| Instant::now() >= t) {
            self.place_at = None;
            self.page.ask_place();
            self.flush();
        }
        if self.wifi_is_back(cx) {
            return Some(Msg::Reload);
        }
        if change.is_none() && self.page_shows() && self.show_page(cx) {
            // Until it has come to rest and is shown in greys.
            self.busy_until = self
                .busy_until
                .max(Instant::now() + Duration::from_millis(1500));
        }
        if !self.page_shows() {
            if let Some(sheet) = &mut self.sheet {
                sheet.still(cx);
            }
        }
        // The minute in the status bar. A page may be open for a long time.
        let change = change.or_else(|| (self.time != cx.time_text()).then_some(Change::Status));
        change.map(Msg::Redraw)
    }
}

/// Start `app` as [`rosie_app::run`] does, with its paper before the display.
pub fn run(app: Browser, env: AppEnv) -> std::io::Result<i32> {
    // Rosie looks for this in the program: it reads USB keyboards itself.
    std::hint::black_box(rosie_app::SDK_INPUT_MARK);
    if env.platform != "sim" {
        let platform = app.paper.before(rosie_app::rosie_platform::eros::open()?);
        return rosie_app::run_with(app, platform, env);
    }
    let root = env
        .sim_root
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("rosie-sim"));
    let (platform, handle) = sim::headless_in(&root);
    if let Some(path) = &env.sim_script {
        let script = rosie_app::parse_script(&std::fs::read_to_string(path)?)
            .map_err(std::io::Error::other)?;
        handle.borrow_mut().script = script;
    }
    let (out, platform) = (env.sim_out.clone(), app.paper.before(platform));
    let code = rosie_app::run_with(app, platform, env)?;
    if let Some(out) = out {
        handle.borrow().save_png(&out)?;
    }
    Ok(code)
}

type UiCx<'a> = rosie_app::rosie_ui::widget::Ctx<'a>;

/// The whole screen: remembers where a finger came down. The SDK asks for the target under
/// it then, and says of a swipe only which way it went.
struct Whole {
    child: El<Msg>,
    finger: Rc<Cell<i32>>,
}

impl Widget<Msg> for Whole {
    fn measure(&mut self, cx: &mut UiCx, max_w: u32, max_h: u32) -> (u32, u32) {
        self.child.measure(cx, max_w, max_h)
    }
    fn layout(&mut self, cx: &mut UiCx, r: Rect) {
        self.child.layout(cx, r);
    }
    fn draw(&self, cx: &mut UiCx, c: &mut Canvas) {
        self.child.draw(cx, c);
    }
    fn rect(&self) -> Rect {
        self.child.rect()
    }
    fn tap(&self, x: i32, y: i32) -> Option<(Msg, Rect)> {
        self.finger.set(y);
        self.child.tap(x, y)
    }
    fn long_press(&self, x: i32, y: i32) -> Option<Msg> {
        self.child.long_press(x, y)
    }
}

/// The page among the widgets: only its place. What is in it is drawn by the sheet.
struct PageView(Rect);

impl Widget<Msg> for PageView {
    fn measure(&mut self, _: &mut UiCx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, max_h)
    }
    fn layout(&mut self, _: &mut UiCx, r: Rect) {
        self.0 = r;
    }
    fn draw(&self, _: &mut UiCx, _: &mut Canvas) {}
    fn rect(&self) -> Rect {
        self.0
    }
    fn tap(&self, x: i32, y: i32) -> Option<(Msg, Rect)> {
        self.0
            .contains(x, y)
            .then(|| (Msg::Page(x - self.0.x, y - self.0.y), Rect::new(x, y, 1, 1)))
    }
}
