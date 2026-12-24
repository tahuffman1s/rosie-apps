//! The app: state, messages and what each one does. Screens are in `views`.

pub mod demo;
mod views;
pub mod widgets;

use std::path::PathBuf;

use rosie_app::rosie_platform::Key as HwKey;
use rosie_app::rosie_ui::refresh::Change;
use rosie_app::{AppEnv, Ctx, Flow, RosieApp, TypedKey};

use crate::calc::{Key, Op};
use crate::eval::Angle;
use crate::store::Save;

/// Calculations on a page of the history.
pub const PER_PAGE: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Calc,
    History,
    /// "Clear the history?"
    ConfirmClear,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// The X: leave (or go back from the history).
    Close,
    /// Home key: leave.
    Quit,
    Back,
    Key(Key),
    /// Basic (0) or scientific (1) keys.
    Keys(usize),
    /// Degrees (0) or radians (1).
    Angle(usize),
    History,
    /// Put the result of the calculation at this place in the history into the expression.
    Use(usize),
    PrevPage,
    NextPage,
    ClearHistory,
    ConfirmClear,
    Redraw,
}

pub struct CalcApp {
    data: PathBuf,
    pub save: Save,
    pub screen: Screen,
    pub page: usize,
}

impl CalcApp {
    pub fn from_env(env: &AppEnv) -> CalcApp {
        let data = env.data.clone();
        CalcApp {
            save: Save::load(&data.join("state.json")),
            data,
            screen: Screen::Calc,
            page: 0,
        }
    }

    fn persist(&self) {
        self.save.save(&self.data.join("state.json"));
    }

    fn quit(&self) -> Flow {
        self.persist();
        Flow::Exit(0)
    }

    fn back(&mut self) -> Flow {
        match self.screen {
            Screen::Calc => self.quit(),
            Screen::History => {
                self.screen = Screen::Calc;
                Flow::Redraw(Change::Screen)
            }
            Screen::ConfirmClear => {
                self.screen = Screen::History;
                Flow::Redraw(Change::Screen)
            }
        }
    }

    fn pages(&self) -> usize {
        self.save.calc.history.len().div_ceil(PER_PAGE).max(1)
    }

    fn press(&mut self, k: Key) -> Flow {
        if !self.save.calc.press(k) {
            return Flow::Stay;
        }
        // The answer and the history are kept as soon as there is something new in them.
        if k == Key::Equals && self.save.calc.done {
            self.persist();
        }
        Flow::Redraw(Change::Content)
    }
}

/// The key a character typed on a USB keyboard stands for.
pub fn typed_key(ch: char) -> Option<Key> {
    Some(match ch {
        '0'..='9' => Key::Digit(ch),
        '.' | ',' => Key::Point,
        '+' => Key::Op(Op::Add),
        '-' => Key::Op(Op::Sub),
        '*' | 'x' | 'X' => Key::Op(Op::Mul),
        '/' => Key::Op(Op::Div),
        '^' => Key::Op(Op::Pow),
        '(' => Key::Open,
        ')' => Key::Close,
        '!' => Key::Postfix("!"),
        '%' => Key::Postfix("%"),
        '=' => Key::Equals,
        'p' => Key::Const("π"),
        'e' => Key::Const("e"),
        _ => return None,
    })
}

/// evdev codes of keys that have no character.
const KEY_ESC: u16 = 1;
const KEY_BACKSPACE: u16 = 14;
const KEY_ENTER: u16 = 28;
const KEY_KPENTER: u16 = 96;
const KEY_DELETE: u16 = 111;

impl RosieApp for CalcApp {
    type Msg = Msg;

    fn view(&mut self, cx: &Ctx) -> rosie_app::rosie_ui::widget::El<Msg> {
        self.main_view(cx)
    }

    fn update(&mut self, msg: Msg, _cx: &mut Ctx) -> Flow {
        match msg {
            Msg::Quit => self.quit(),
            Msg::Close | Msg::Back => self.back(),
            Msg::Key(k) => self.press(k),
            Msg::Keys(i) => {
                let sci = i == 1;
                if sci == self.save.scientific {
                    return Flow::Stay;
                }
                self.save.scientific = sci;
                self.persist();
                Flow::Redraw(Change::Screen)
            }
            Msg::Angle(i) => {
                let a = if i == 1 { Angle::Rad } else { Angle::Deg };
                if a == self.save.calc.angle {
                    return Flow::Stay;
                }
                self.save.calc.angle = a;
                self.persist();
                Flow::Redraw(Change::Content)
            }
            Msg::History => {
                self.page = 0;
                self.screen = Screen::History;
                Flow::Redraw(Change::Screen)
            }
            Msg::Use(i) => {
                let Some(e) = self.save.calc.history.get(i) else {
                    return Flow::Stay;
                };
                let v = e.value;
                self.save.calc.insert(v);
                self.screen = Screen::Calc;
                Flow::Redraw(Change::Screen)
            }
            Msg::PrevPage | Msg::NextPage => {
                let p = if matches!(msg, Msg::NextPage) {
                    (self.page + 1).min(self.pages() - 1)
                } else {
                    self.page.saturating_sub(1)
                };
                if p == self.page {
                    return Flow::Stay;
                }
                self.page = p;
                Flow::Redraw(Change::Content)
            }
            Msg::ClearHistory => {
                self.screen = Screen::ConfirmClear;
                Flow::Redraw(Change::Screen)
            }
            Msg::ConfirmClear => {
                self.save.calc.history.clear();
                self.persist();
                self.page = 0;
                self.screen = Screen::History;
                Flow::Redraw(Change::Screen)
            }
            Msg::Redraw => Flow::Redraw(Change::Screen),
        }
    }

    /// A USB keyboard types into the expression: digits, signs, Enter or = for the answer,
    /// Backspace, Delete or Esc to clear.
    fn typed(&mut self, key: TypedKey, cx: &mut Ctx) -> Option<Msg> {
        if !key.down {
            return None;
        }
        if self.screen == Screen::Calc && !key.mods.ctrl && !key.mods.alt && !key.mods.meta {
            let k = match key.code {
                KEY_BACKSPACE => Some(Key::Back),
                KEY_ENTER | KEY_KPENTER => Some(Key::Equals),
                KEY_DELETE => Some(Key::Clear),
                // Esc clears what is typed first; with nothing typed it goes back as usual.
                KEY_ESC if !self.save.calc.pieces.is_empty() => Some(Key::Clear),
                _ => key.ch.and_then(typed_key),
            };
            if let Some(k) = k {
                return Some(Msg::Key(k));
            }
        }
        rosie_app::rosie_platform::nav_key(key.code, key.mods).and_then(|k| self.key(k, cx))
    }

    fn devices_changed(&mut self, _keyboards: u8, _pointers: u8, _cx: &mut Ctx) -> Option<Msg> {
        Some(Msg::Redraw)
    }

    fn key(&mut self, key: HwKey, _cx: &mut Ctx) -> Option<Msg> {
        match (key, self.screen) {
            (HwKey::Back, _) => Some(Msg::Back),
            (HwKey::Home, _) => Some(Msg::Quit),
            (HwKey::Enter, Screen::Calc) => Some(Msg::Key(Key::Equals)),
            (HwKey::PageForward, Screen::History) => Some(Msg::NextPage),
            (HwKey::PageBack, Screen::History) => Some(Msg::PrevPage),
            _ => None,
        }
    }
}
