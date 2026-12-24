//! Rosie UI for the button remapper: keys x contexts list, per-key press editor,
//! action picker, settings, "press a key" test view.

use crate::keymap::*;
use crate::press::{Output, RawKey, TestView};
use crate::{format, KEYMAP_PATH};
use rosie_app::rosie_platform::{nav_key, Key};
use rosie_app::rosie_ui::icons::Icon;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, AppEnv, Ctx, Flow, RosieApp, TypedKey};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use std::time::Instant;

const PER_PAGE: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Main,
    Key(LogicalKey),
    Picker {
        key: LogicalKey,
        kind: PressKind,
        page: usize,
    },
    Settings,
    Test,
    Confirm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    /// Close button or Home key: up one level, or leave.
    Up,
    Ctx(usize),
    OpenKey(LogicalKey),
    Pick(PressKind),
    Choose(Action),
    Page(i32),
    OpenSettings,
    LongDelta(i32),
    DoubleDelta(i32),
    Reset,
    Save,
    SaveExit,
    Discard,
    Cancel,
    OpenTest,
    /// Raw key event for the test view: key, down, time in ms.
    KeyEv(Key, bool, u64),
    /// A key of a USB keyboard, for the test view.
    TypedEv(TypedKey),
    /// Resolver deadline check.
    Tick,
    TestCtx(usize),
    TestExit,
}

pub struct Buttons {
    pub path: PathBuf,
    pub map: Keymap,
    saved: Keymap,
    pub ctx: Context,
    pub screen: Screen,
    pub warnings: Vec<String>,
    pub status: String,
    test: TestView,
    /// The last USB keyboard keys seen in the test view, newest last.
    pub typed_log: Vec<String>,
    /// Test-view results so far (shared so tests can inspect them after the run).
    pub results: Rc<RefCell<Vec<Output>>>,
    /// Last key event time and when we saw it, to estimate "now" in ticks.
    clock: (u64, Instant),
}

/// A representative evdev code for a platform key (the SDK delivers `Key`, not raw codes).
pub fn code_for(key: Key) -> u16 {
    match key {
        Key::PageBack => LogicalKey::PageBack.codes()[0],
        Key::PageForward => LogicalKey::PageForward.codes()[0],
        Key::Home => LogicalKey::Home.codes()[0],
        Key::Menu => LogicalKey::Menu.codes()[0],
        Key::Back => LogicalKey::Back.codes()[0],
        Key::Enter => LogicalKey::Enter.codes()[0],
        Key::Power => LogicalKey::Power.codes()[0],
        Key::Other(c) => c,
    }
}

/// One line for a USB keyboard key: `code 30 'a' down shift`, `code 14 up`, `code 30 'a' repeat`.
pub fn describe_typed(k: &TypedKey) -> String {
    let mut s = format!("code {}", k.code);
    if let Some(c) = k.ch {
        s += &format!(" {c:?}");
    }
    s += if !k.down {
        " up"
    } else if k.repeat {
        " repeat"
    } else {
        " down"
    };
    for (on, name) in [
        (k.mods.shift, "shift"),
        (k.mods.ctrl, "ctrl"),
        (k.mods.alt, "alt"),
        (k.mods.altgr, "altgr"),
        (k.mods.meta, "meta"),
        (k.mods.caps_lock, "caps"),
    ] {
        if on {
            s += " ";
            s += name;
        }
    }
    s
}

pub fn keymap_path(env: &AppEnv) -> PathBuf {
    match &env.sim_root {
        Some(r) => r.join("eros/keymap.toml"),
        None => PathBuf::from(KEYMAP_PATH),
    }
}

impl Buttons {
    pub fn new(path: PathBuf) -> Self {
        let loaded = format::load(&path);
        Buttons {
            path,
            saved: loaded.keymap.clone(),
            test: TestView::new(loaded.keymap.clone(), Context::Reader),
            typed_log: Vec::new(),
            map: loaded.keymap,
            ctx: Context::Reader,
            screen: Screen::Main,
            warnings: loaded.warnings,
            status: String::new(),
            results: Rc::default(),
            clock: (0, Instant::now()),
        }
    }

    pub fn dirty(&self) -> bool {
        self.map != self.saved
    }

    fn save(&mut self) -> bool {
        match format::save(&self.path, &self.map) {
            Ok(()) => {
                self.saved = self.map.clone();
                self.status = "Saved".into();
                true
            }
            Err(e) => {
                self.status = format!("Could not save: {e}");
                false
            }
        }
    }

    fn summary(&self, key: LogicalKey) -> String {
        let mut parts = Vec::new();
        for kind in PressKind::ALL {
            let a = self.map.action(self.ctx, key, kind);
            if kind == PressKind::Short || a != Action::None {
                parts.push(format!("{}: {}", kind.label(), a.label()));
            }
        }
        parts.join("  ")
    }

    fn ctx_bar(&self, on: impl Fn(usize) -> Msg + 'static) -> El<Msg> {
        let labels = Context::ALL.iter().map(|c| c.label().to_string()).collect();
        let sel = Context::ALL
            .iter()
            .position(|c| *c == self.ctx)
            .unwrap_or(0);
        segmented(labels, sel, on).el()
    }

    fn body(&mut self) -> (String, El<Msg>) {
        match self.screen {
            Screen::Main => {
                let pad = |e: El<Msg>| padding(Insets::xy(MARGIN, 0), e).el();
                let mut list = column(vec![]);
                for key in LogicalKey::ALL {
                    list = list.push(
                        list_row(key.label())
                            .subtitle(self.summary(key))
                            .trailing(Trailing::Chevron)
                            .on_tap(Msg::OpenKey(key))
                            .el(),
                    );
                }
                let mut note = String::new();
                if self.dirty() {
                    note.push_str("Unsaved changes. ");
                }
                note.push_str(&self.status);
                if !self.warnings.is_empty() {
                    note.push_str(&format!(
                        " {} warning(s) reading keymap.toml.",
                        self.warnings.len()
                    ));
                }
                let rows = vec![
                    pad(self.ctx_bar(Msg::Ctx)),
                    list.el(),
                    pad(label(note, CAPTION).lines(2).el()),
                    pad(row(vec![])
                        .gap(L)
                        .flex(1, secondary("Settings", Msg::OpenSettings).el())
                        .flex(1, secondary("Test keys", Msg::OpenTest).el())
                        .el()),
                    pad(row(vec![])
                        .gap(L)
                        .flex(1, quiet("Reset", Msg::Reset).el())
                        .flex(1, primary("Save", Msg::Save).el())
                        .el()),
                ];
                (
                    "Buttons".into(),
                    column(rows).gap(M).padding(Insets::xy(0, M)).el(),
                )
            }
            Screen::Key(key) => {
                let mut list = column(vec![]);
                for kind in PressKind::ALL {
                    let a = self.map.action(self.ctx, key, kind);
                    list = list.push(
                        list_row(kind.label())
                            .subtitle(match kind {
                                PressKind::Long => format!("Hold {} ms", self.map.long_press_ms),
                                PressKind::Double if self.map.double_press_ms == 0 => {
                                    "Off: turn on in Settings".into()
                                }
                                PressKind::Double => {
                                    format!("Within {} ms", self.map.double_press_ms)
                                }
                                PressKind::Short => "Quick tap".into(),
                            })
                            .trailing(Trailing::Text(a.label().into()))
                            .on_tap(Msg::Pick(kind))
                            .el(),
                    );
                }
                let body = column(vec![
                    column(vec![])
                        .padding(Insets::xy(MARGIN, 0))
                        .push(self.ctx_bar(Msg::Ctx))
                        .el(),
                    list.el(),
                ])
                .gap(M)
                .padding(Insets::xy(0, M));
                (key.label().to_string(), body.el())
            }
            Screen::Picker { key, kind, page } => {
                let cur = self.map.action(self.ctx, key, kind);
                let (range, pages) = page_range(Action::ALL.len(), PER_PAGE, page);
                let mut list = column(vec![]);
                for a in &Action::ALL[range] {
                    let mut r = list_row(a.label()).on_tap(Msg::Choose(*a));
                    if *a == cur {
                        r = r.trailing(Trailing::Text("current".into()));
                    }
                    list = list.push(r.el());
                }
                let body = column(vec![])
                    .gap(M)
                    .padding(Insets::xy(0, M))
                    .push(list.el())
                    .push(
                        padding(
                            Insets::xy(MARGIN, 0),
                            pager(page.min(pages - 1), pages, Msg::Page(-1), Msg::Page(1)).el(),
                        )
                        .el(),
                    );
                (format!("{}: {}", key.label(), kind.label()), body.el())
            }
            Screen::Settings => {
                let stepper = |title: &str, value: String, dec: Msg, inc: Msg| -> El<Msg> {
                    column(vec![
                        label(title, LABEL).el(),
                        row(vec![])
                            .gap(L)
                            .cross(Cross::Center)
                            .fixed(TARGET, secondary("", dec).icon(Icon::Minus).el())
                            .flex(1, label(value, HEADLINE).center().el())
                            .fixed(TARGET, secondary("", inc).icon(Icon::Plus).el())
                            .el(),
                    ])
                    .gap(S)
                    .el()
                };
                let dbl = if self.map.double_press_ms == 0 {
                    "Off".to_string()
                } else {
                    format!("{} ms", self.map.double_press_ms)
                };
                let body = column(vec![
                    stepper(
                        "Long press time",
                        format!("{} ms", self.map.long_press_ms),
                        Msg::LongDelta(-1),
                        Msg::LongDelta(1),
                    ),
                    stepper("Double press window", dbl, Msg::DoubleDelta(-1), Msg::DoubleDelta(1)),
                    label(
                        "With double press on, a short press of a key that has a double-press action waits for the window.",
                        CAPTION,
                    )
                    .lines(3)
                    .el(),
                ])
                .gap(XL)
                .padding(Insets::xy(MARGIN, XXL));
                ("Settings".into(), body.el())
            }
            Screen::Test => {
                let head = self.test.headline();
                let mut hist = column(vec![]).gap(S);
                for o in self.test.history().iter().rev().take(6) {
                    let l = TestView::describe(o);
                    hist = hist.push(
                        label(format!("{}: {}", l.title, l.detail), BODY)
                            .lines(1)
                            .el(),
                    );
                }
                let mut typed_hist = column(vec![]).gap(S);
                if !self.typed_log.is_empty() {
                    typed_hist = typed_hist.push(label("Keyboard", CAPTION).lines(1).el());
                }
                for l in self.typed_log.iter().rev() {
                    typed_hist = typed_hist.push(label(l.clone(), BODY).lines(1).el());
                }
                let body = column(vec![
                    self.ctx_bar(Msg::TestCtx),
                    label(head.title, HEADLINE).center().lines(2).el(),
                    label(head.detail, BODY).center().el(),
                    hist.el(),
                    typed_hist.el(),
                    label(
                        "Every key, including Home and Power, is captured here. Hold a key for a long press; press twice quickly for a double press (turn it on in Settings).",
                        CAPTION,
                    )
                    .lines(4)
                    .el(),
                    primary("Exit test", Msg::TestExit).el(),
                ])
                .gap(XL)
                .padding(Insets::xy(MARGIN, XXL));
                ("Press a key".into(), body.el())
            }
            Screen::Confirm => {
                let body = column(vec![
                    label("Save your changes before leaving?", HEADLINE)
                        .center()
                        .lines(3)
                        .el(),
                    primary("Save and leave", Msg::SaveExit).el(),
                    secondary("Leave without saving", Msg::Discard).el(),
                    quiet("Keep editing", Msg::Cancel).el(),
                ])
                .gap(XL)
                .padding(Insets::xy(MARGIN, XXL));
                ("Unsaved changes".into(), body.el())
            }
        }
    }

    fn set_ctx(&mut self, i: usize) {
        if let Some(c) = Context::ALL.get(i) {
            self.ctx = *c;
        }
    }
}

fn step(values: &[u32], cur: u32, delta: i32) -> u32 {
    let i = values
        .iter()
        .position(|v| *v >= cur)
        .unwrap_or(values.len() - 1) as i32;
    values[(i + delta).clamp(0, values.len() as i32 - 1) as usize]
}

impl RosieApp for Buttons {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        let (title, body) = self.body();
        app_frame(cx, &title, Msg::Up, body)
    }

    fn key(&mut self, key: Key, _cx: &mut Ctx) -> Option<Msg> {
        match (self.screen, key) {
            (Screen::Test, _) => None, // handled in key_event
            (_, Key::Home) => Some(Msg::Up),
            (Screen::Picker { .. }, Key::PageForward) => Some(Msg::Page(1)),
            (Screen::Picker { .. }, Key::PageBack) => Some(Msg::Page(-1)),
            _ => None,
        }
    }

    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        if self.screen == Screen::Test {
            return Some(Msg::TypedEv(key));
        }
        if key.down {
            nav_key(key.code, key.mods).and_then(|k| self.key(k, cx))
        } else {
            None
        }
    }

    fn key_event(&mut self, key: Key, down: bool, time_ms: u64, cx: &mut Ctx) -> Option<Msg> {
        if self.screen == Screen::Test {
            return Some(Msg::KeyEv(key, down, time_ms));
        }
        if down {
            self.key(key, cx)
        } else {
            None
        }
    }

    fn tick_every(&self) -> Option<Duration> {
        (self.screen == Screen::Test).then_some(Duration::from_millis(50))
    }

    fn tick(&mut self, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Tick)
    }

    fn update(&mut self, msg: Msg, _cx: &mut Ctx) -> Flow {
        let screen = Flow::Redraw(Change::Screen);
        let content = Flow::Redraw(Change::Content);
        match msg {
            Msg::Up => match self.screen {
                Screen::Main if self.dirty() => {
                    self.screen = Screen::Confirm;
                    screen
                }
                Screen::Main => Flow::Exit(0),
                Screen::Key(_) | Screen::Settings | Screen::Test => {
                    self.screen = Screen::Main;
                    screen
                }
                Screen::Picker { key, .. } => {
                    self.screen = Screen::Key(key);
                    screen
                }
                Screen::Confirm => {
                    self.screen = Screen::Main;
                    screen
                }
            },
            Msg::Ctx(i) => {
                self.set_ctx(i);
                content
            }
            Msg::OpenKey(k) => {
                self.screen = Screen::Key(k);
                screen
            }
            Msg::Pick(kind) => {
                if let Screen::Key(key) = self.screen {
                    self.screen = Screen::Picker { key, kind, page: 0 };
                }
                screen
            }
            Msg::Choose(a) => {
                if let Screen::Picker { key, kind, .. } = self.screen {
                    self.map.set(self.ctx, key, kind, a);
                    self.status.clear();
                    self.screen = Screen::Key(key);
                }
                screen
            }
            Msg::Page(d) => {
                if let Screen::Picker { key, kind, page } = self.screen {
                    let pages = Action::ALL.len().div_ceil(PER_PAGE);
                    let np = (page as i32 + d).clamp(0, pages as i32 - 1) as usize;
                    self.screen = Screen::Picker {
                        key,
                        kind,
                        page: np,
                    };
                }
                content
            }
            Msg::OpenSettings => {
                self.screen = Screen::Settings;
                screen
            }
            Msg::LongDelta(d) => {
                let vals: Vec<u32> = (3..=15).map(|v| v * 100).collect();
                let v = step(&vals, self.map.long_press_ms, d);
                let _ = self.map.set_long_press_ms(v);
                content
            }
            Msg::DoubleDelta(d) => {
                let v = step(&[0, 200, 300, 400, 500, 600], self.map.double_press_ms, d);
                let _ = self.map.set_double_press_ms(v);
                content
            }
            Msg::Reset => {
                self.map = Keymap::defaults();
                self.status = "Defaults restored; save to keep them.".into();
                content
            }
            Msg::Save => {
                self.save();
                content
            }
            Msg::SaveExit => {
                if self.save() {
                    Flow::Exit(0)
                } else {
                    self.screen = Screen::Main;
                    screen
                }
            }
            Msg::Discard => Flow::Exit(0),
            Msg::Cancel => {
                self.screen = Screen::Main;
                screen
            }
            Msg::OpenTest => {
                self.test = TestView::new(self.map.clone(), self.ctx);
                self.screen = Screen::Test;
                screen
            }
            Msg::TestCtx(i) => {
                self.set_ctx(i);
                self.test.resolver_mut().set_context(self.ctx);
                content
            }
            Msg::KeyEv(k, down, t) => {
                self.clock = (t, Instant::now());
                let before = self.test.count();
                self.test.feed(RawKey {
                    code: code_for(k),
                    down,
                    time_ms: t,
                });
                if self.test.count() != before {
                    *self.results.borrow_mut() = self.test.history().to_vec();
                    content
                } else {
                    Flow::Stay
                }
            }
            Msg::TypedEv(k) => {
                self.typed_log.push(describe_typed(&k));
                if self.typed_log.len() > 4 {
                    self.typed_log.remove(0);
                }
                content
            }
            Msg::Tick => {
                let now = self.clock.0 + self.clock.1.elapsed().as_millis() as u64;
                let before = self.test.count();
                self.test.tick(now);
                if self.test.count() != before {
                    *self.results.borrow_mut() = self.test.history().to_vec();
                    content
                } else {
                    Flow::Stay
                }
            }
            Msg::TestExit => {
                self.screen = Screen::Main;
                screen
            }
        }
    }
}

pub fn main() {
    let env = AppEnv::from_env();
    let path = keymap_path(&env);
    rosie_app::run(Buttons::new(path))
}
