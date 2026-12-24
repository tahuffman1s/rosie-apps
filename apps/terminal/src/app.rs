//! The Rosie UI of the terminal: a Session on /bin/sh, the grid drawn with fixed-width
//! cells (the bundled fonts are proportional), an on-screen keyboard plus a row for
//! Esc/Tab/Ctrl/arrows, partial refresh from the screen's damage.

use crate::keys::{from_typed, Key, Mods};
use crate::screen::{Attr, Cell};
use crate::{grid_size, Session};
use rosie_app::rosie_platform::Key as HwKey;
use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::rosie_ui::text::Text;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{self, *};
use rosie_app::rosie_ui::Rect;
use rosie_app::{app_frame, Ctx, Flow, RosieApp, TypedKey};
use std::time::Duration;

const FONT_PT: [f32; 6] = [7.0, 8.0, 9.0, 10.0, 11.0, 12.0];
const DEFAULT_FONT: usize = 2;
const CTRL_H: u32 = 56;
const KB_H: u32 = 400;
const TERM_PAD: i32 = 8;
const FRAME_H: u32 = STATUS_H + 72;
const FULL_EVERY: u32 = 40;
const SCROLLBACK: usize = 1000;

fn mono(pt: f32) -> TextStyle {
    TextStyle::new(Family::Mono, pt, 400, 1.2)
}

/// Cell size in px for a font size in pt, from the real advance of the monospace font.
pub fn cell_size(text: &mut Text, pt: f32) -> (u32, u32) {
    let st = mono(pt);
    let w = text.width(&"M".repeat(10), &st);
    let h = (st.px() * st.line_height).ceil() as u32;
    (((w as f32 / 10.0).round() as u32).max(1), h)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Close,
    Kb(KeyPress),
    Send(Key),
    /// A key of a USB keyboard, already translated.
    Hw(Key, Mods),
    /// Keyboards attached (hot-plug).
    Keyboards(u8),
    Ctrl,
    FontSmaller,
    FontBigger,
    FullRefresh,
    ToggleKeyboard,
    ScrollOlder,
    ScrollNewer,
    Poll,
}

pub struct TerminalApp {
    pub session: Option<Session>,
    kb: KeyboardState,
    show_kb: bool,
    /// A USB keyboard is attached: no on-screen keyboard, no key row.
    hw: bool,
    ctrl: bool,
    font: usize,
    /// Lines scrolled back from the live screen.
    offset: usize,
    size: (u32, u32),
    text: Text,
    cells: [(u32, u32); 6],
    redraws: u32,
    /// Set while handling a poll: no damage means nothing to redraw.
    idle_ok: bool,
}

impl TerminalApp {
    /// `argv` None: /bin/sh. `size` is the screen size in px.
    pub fn new(size: (u32, u32), argv: Option<Vec<String>>) -> TerminalApp {
        let mut app = TerminalApp {
            session: None,
            kb: KeyboardState::default(),
            show_kb: true,
            hw: false,
            ctrl: false,
            font: DEFAULT_FONT,
            offset: 0,
            size,
            text: Text::new(),
            cells: [(0, 0); 6],
            redraws: 0,
            idle_ok: false,
        };
        for (i, c) in app.cells.iter_mut().enumerate() {
            *c = cell_size(&mut app.text, FONT_PT[i]);
        }
        let (cols, rows) = app.grid();
        let argv = argv.unwrap_or_else(|| vec!["/bin/sh".into()]);
        let refs: Vec<&str> = argv.iter().map(|s| s.as_str()).collect();
        app.session = Session::new(&refs, cols, rows, SCROLLBACK).ok();
        if let Some(s) = app.session.as_mut() {
            // Let the first prompt arrive so the first frame is not empty.
            s.pty.wait_readable(300);
            let _ = s.pump();
        }
        app
    }

    pub fn grid(&self) -> (u16, u16) {
        let (cw, ch) = self.cells[self.font];
        let kb = if self.kb_visible() { KB_H } else { 0 };
        let bars = if self.hw { 1 } else { 2 };
        let h = self
            .size
            .1
            .saturating_sub(FRAME_H + bars * (CTRL_H + S as u32) + kb + 2 * TERM_PAD as u32);
        let w = self.size.0.saturating_sub(2 * TERM_PAD as u32);
        grid_size(w, h, cw, ch)
    }

    /// The on-screen keyboard shows when asked for and no hardware keyboard is attached.
    fn kb_visible(&self) -> bool {
        self.show_kb && !self.hw
    }

    fn resize(&mut self) {
        let (c, r) = self.grid();
        if let Some(s) = self.session.as_mut() {
            let _ = s.resize(c, r);
        }
        self.offset = 0;
    }

    fn pump(&mut self, wait_ms: i32) -> bool {
        let Some(s) = self.session.as_mut() else {
            return false;
        };
        if wait_ms > 0 {
            s.pty.wait_readable(wait_ms);
        }
        let open = s.pump().unwrap_or(false);
        let _ = s.pty.try_wait();
        open
    }

    fn send(&mut self, key: Key) {
        let mods = if std::mem::take(&mut self.ctrl) {
            Mods::CTRL
        } else {
            Mods::NONE
        };
        self.send_mods(key, mods);
    }

    fn send_mods(&mut self, key: Key, mods: Mods) {
        self.offset = 0;
        if let Some(s) = self.session.as_mut() {
            let _ = s.send_key(key, mods);
        }
    }

    /// Redraw decision after the model changed.
    fn after(&mut self, cx: &mut Ctx, change: Change) -> Flow {
        let Some(s) = self.session.as_mut() else {
            return Flow::Redraw(change);
        };
        let d = s.term.screen.take_damage();
        self.redraws += 1;
        if d.full || self.redraws.is_multiple_of(FULL_EVERY) {
            cx.request_full_refresh();
            return Flow::Redraw(Change::Screen);
        }
        if d.is_empty() && self.idle_ok {
            return Flow::Stay;
        }
        Flow::Redraw(change)
    }

    fn scroll(&mut self, older: bool) {
        let Some(s) = self.session.as_ref() else {
            return;
        };
        let page = (s.term.screen.rows() as usize).saturating_sub(1).max(1);
        let max = s.term.screen.scrollback_len();
        self.offset = if older {
            (self.offset + page).min(max)
        } else {
            self.offset.saturating_sub(page)
        };
    }

    fn snapshot(&self) -> (Vec<Vec<Cell>>, Option<(u16, u16)>) {
        let Some(s) = self.session.as_ref() else {
            return (vec![], None);
        };
        let scr = &s.term.screen;
        let (rows, cols) = (scr.rows() as usize, scr.cols() as usize);
        let sb = scr.scrollback_len();
        let total = sb + rows;
        let start = total - rows - self.offset.min(sb);
        let mut out = Vec::with_capacity(rows);
        for i in start..start + rows {
            let mut line: Vec<Cell> = if i < sb {
                scr.scrollback_row(i).unwrap_or(&[]).to_vec()
            } else {
                scr.row_cells((i - sb) as u16).to_vec()
            };
            line.resize(cols, Cell::default());
            out.push(line);
        }
        let cursor = (self.offset == 0 && scr.cursor_visible()).then(|| scr.cursor());
        (out, cursor)
    }
}

impl RosieApp for TerminalApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> El<Msg> {
        let (rows, cursor) = self.snapshot();
        let pt = FONT_PT[self.font];
        let term = TermView {
            rows,
            cursor,
            pt,
            cell: self.cells[self.font],
            r: Rect::new(0, 0, 0, 0),
        };
        let b = |label: &str, m: Msg, on: bool| -> El<Msg> {
            if on {
                primary(label, m).el()
            } else {
                secondary(label, m).el()
            }
        };
        let controls = row(vec![])
            .gap(S)
            .flex(1, b("A-", Msg::FontSmaller, false))
            .flex(1, b("A+", Msg::FontBigger, false))
            .flex(2, b("Refresh", Msg::FullRefresh, false))
            .flex(2, b("Keyboard", Msg::ToggleKeyboard, self.kb_visible()));
        let keys = row(vec![])
            .gap(S)
            .flex(1, b("Esc", Msg::Send(Key::Esc), false))
            .flex(1, b("Tab", Msg::Send(Key::Tab), false))
            .flex(1, b("Ctrl", Msg::Ctrl, self.ctrl))
            .flex(1, b("<", Msg::Send(Key::Left), false))
            .flex(1, b("^", Msg::Send(Key::Up), false))
            .flex(1, b("v", Msg::Send(Key::Down), false))
            .flex(1, b(">", Msg::Send(Key::Right), false));
        let mut body = column(vec![])
            .gap(S)
            .padding(Insets::new(TERM_PAD, TERM_PAD, 0, TERM_PAD))
            .flex(1, term.el())
            .fixed(CTRL_H, controls.el());
        if !self.hw {
            body = body.fixed(CTRL_H, keys.el());
        }
        // The keyboard goes edge to edge, as in every app; the rest keeps the terminal's margin.
        let mut body = column(vec![]).gap(S).flex(1, body.el());
        if self.kb_visible() {
            body = body.fixed(KB_H, keyboard(self.kb, Msg::Kb).cursor_keys(true).el());
        }
        let title = if self.offset > 0 {
            format!("Terminal  [-{}]", self.offset)
        } else {
            "Terminal".to_string()
        };
        app_frame(cx, &title, Msg::Close, body.el())
    }

    fn update(&mut self, msg: Msg, cx: &mut Ctx) -> Flow {
        match msg {
            Msg::Close => return Flow::Exit(0),
            Msg::Poll => {
                let open = self.pump(0);
                if !open {
                    return Flow::Exit(0);
                }
                if self.offset > 0 {
                    return Flow::Stay;
                }
                self.idle_ok = true;
                let f = self.after(cx, Change::Content);
                self.idle_ok = false;
                return f;
            }
            Msg::Kb(k) => {
                let mut scratch = String::new();
                match k {
                    KeyPress::Char(c) => {
                        let c = if self.kb.shift || self.kb.caps {
                            c.to_ascii_uppercase()
                        } else {
                            c
                        };
                        self.kb.apply(KeyPress::Char(c), &mut scratch);
                        self.send(Key::Char(c));
                    }
                    KeyPress::Space => self.send(Key::Char(' ')),
                    KeyPress::Backspace => self.send(Key::Backspace),
                    KeyPress::Enter => self.send(Key::Enter),
                    KeyPress::Left => self.send(Key::Left),
                    KeyPress::Right => self.send(Key::Right),
                    KeyPress::Hide => {
                        self.show_kb = false;
                        self.resize();
                        return self.after(cx, Change::Screen);
                    }
                    other => {
                        self.kb.apply(other, &mut scratch);
                        return Flow::Redraw(Change::Content);
                    }
                }
            }
            Msg::Send(k) => self.send(k),
            Msg::Hw(k, m) => self.send_mods(k, m),
            Msg::Keyboards(n) => {
                let hw = n > 0;
                if hw == self.hw {
                    return Flow::Stay;
                }
                self.hw = hw;
                self.ctrl = false;
                self.resize();
                self.pump(50);
                return self.after(cx, Change::Screen);
            }
            Msg::Ctrl => {
                self.ctrl = !self.ctrl;
                return Flow::Redraw(Change::Content);
            }
            Msg::FontSmaller | Msg::FontBigger => {
                let f = if msg == Msg::FontBigger {
                    (self.font + 1).min(FONT_PT.len() - 1)
                } else {
                    self.font.saturating_sub(1)
                };
                if f != self.font {
                    self.font = f;
                    self.resize();
                    self.pump(80);
                    return self.after(cx, Change::Screen);
                }
                return Flow::Stay;
            }
            Msg::FullRefresh => {
                self.pump(100);
                if let Some(s) = self.session.as_mut() {
                    s.term.screen.request_full_refresh();
                }
                cx.request_full_refresh();
                return self.after(cx, Change::Screen);
            }
            Msg::ToggleKeyboard => {
                self.show_kb = !self.show_kb;
                self.resize();
                self.pump(50);
                return self.after(cx, Change::Screen);
            }
            Msg::ScrollOlder | Msg::ScrollNewer => {
                let before = self.offset;
                self.scroll(msg == Msg::ScrollOlder);
                return if before == self.offset {
                    Flow::Stay
                } else {
                    Flow::Redraw(Change::Content)
                };
            }
        }
        // Keys: wait briefly for the echo so it lands in the same refresh.
        if !self.pump(120) {
            return Flow::Exit(0);
        }
        self.after(cx, Change::Content)
    }

    fn key(&mut self, key: HwKey, _cx: &mut Ctx) -> Option<Msg> {
        match key {
            HwKey::PageBack => Some(Msg::ScrollOlder),
            HwKey::PageForward => Some(Msg::ScrollNewer),
            HwKey::Enter => Some(Msg::Send(Key::Enter)),
            HwKey::Back => Some(Msg::Send(Key::Esc)),
            _ => None,
        }
    }

    fn typed(&mut self, key: TypedKey, _cx: &mut Ctx) -> Option<Msg> {
        let (k, m) = from_typed(&key)?;
        // Shift+PageUp / PageDown scroll the history, as in xterm.
        match (k, m.shift) {
            (Key::PageUp, true) => return Some(Msg::ScrollOlder),
            (Key::PageDown, true) => return Some(Msg::ScrollNewer),
            _ => {}
        }
        Some(Msg::Hw(k, m))
    }

    fn devices_changed(&mut self, keyboards: u8, _pointers: u8, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Keyboards(keyboards))
    }

    fn tick(&mut self, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Poll)
    }

    fn tick_every(&self) -> Option<Duration> {
        Some(Duration::from_millis(100))
    }
}

/// The cell grid.
struct TermView {
    rows: Vec<Vec<Cell>>,
    cursor: Option<(u16, u16)>,
    pt: f32,
    cell: (u32, u32),
    r: Rect,
}

impl<M> widget::Widget<M> for TermView {
    fn measure(&mut self, _: &mut widget::Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, max_h)
    }
    fn layout(&mut self, _: &mut widget::Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut widget::Ctx, c: &mut Canvas) {
        let (cw, ch) = self.cell;
        let cols = self.rows.first().map_or(0, |l| l.len()) as u32;
        let (gw, gh) = (cols * cw, self.rows.len() as u32 * ch);
        let ox = self.r.x + (self.r.w.saturating_sub(gw) / 2) as i32;
        let oy = self.r.y;
        c.stroke_rounded(
            Rect::new(self.r.x, self.r.y, self.r.w, (gh + 4).min(self.r.h)),
            2.0,
            1.0,
            LINE,
        );
        let style = |a: Attr, grey: u8| {
            let mut m = mono(self.pt).color(grey);
            m.weight = if a.bold { 700 } else { 400 };
            m
        };
        for (ri, line) in self.rows.iter().enumerate() {
            let y = oy + 2 + (ri as u32 * ch) as i32;
            for (ci, cell) in line.iter().enumerate() {
                let x = ox + (ci as u32 * cw) as i32;
                let cursor = self.cursor == Some((ri as u16, ci as u16));
                let inv = cell.attr.inverse != cursor;
                let cell_r = Rect::new(x, y, cw, ch);
                if inv {
                    c.fill_rect(cell_r, INK);
                }
                if cell.ch != ' ' && cell.ch != '\0' {
                    let grey = if inv { PAPER } else { INK };
                    let mut buf = [0u8; 4];
                    let s = cell.ch.encode_utf8(&mut buf);
                    cx.text.draw(
                        c,
                        s,
                        &style(cell.attr, grey),
                        Rect::new(x, y, cw + 2, ch),
                        TextAlign::Left,
                        Some(1),
                    );
                }
                if cell.attr.underline {
                    c.fill_rect(
                        Rect::new(x, y + ch as i32 - 2, cw, 1),
                        if inv { PAPER } else { INK },
                    );
                }
            }
        }
        let _ = gh;
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

/// Entry point used by the `terminal` binary.
pub fn main() {
    let argv = std::env::var("EROS_TERM_CMD")
        .ok()
        .map(|c| vec!["/bin/sh".to_string(), "-c".into(), c]);
    rosie_app::run(TerminalApp::new((825, 1200), argv))
}
