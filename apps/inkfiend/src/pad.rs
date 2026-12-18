//! The screen while playing: the picture at the top, the controls under it.
//!
//! Everything is black and white, so that a button going down or up goes to the panel in
//! its quickest mode, only its own rectangle, and the picture is never touched. A button is
//! held for as long as a finger is on it; a finger can slide from one to another (a thumb
//! on the direction pad does), and several fingers hold several buttons.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::{INK, PAPER};
use rosie_app::rosie_ui::Rect;

use crate::dots::{PH, PW};
use crate::engine::key;
use crate::text;

/// The panel.
pub const SW: i32 = 825;
pub const SH: i32 = 1200;
/// Where the picture is: below the strip Rosie keeps for its quick settings (the top 40
/// dots), across the width.
pub const PICTURE: Rect = Rect::new((SW - PW as i32) / 2, 44, PW as u32, PH as u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Btn {
    Forward,
    Back,
    TurnLeft,
    TurnRight,
    StrafeLeft,
    StrafeRight,
    Fire,
    Use,
    /// Held down by a tap, let go by the next.
    Run,
    PrevWeapon,
    NextWeapon,
    Map,
    Menu,
    Enter,
    /// The app's own: the picture's lightness.
    Light,
}

pub const ALL: [Btn; 15] = [
    Btn::Forward,
    Btn::Back,
    Btn::TurnLeft,
    Btn::TurnRight,
    Btn::StrafeLeft,
    Btn::StrafeRight,
    Btn::Fire,
    Btn::Use,
    Btn::Run,
    Btn::PrevWeapon,
    Btn::NextWeapon,
    Btn::Map,
    Btn::Menu,
    Btn::Enter,
    Btn::Light,
];

impl Btn {
    pub fn bit(self) -> u32 {
        1 << ALL.iter().position(|b| *b == self).unwrap_or(0)
    }

    /// The key it sends to the engine. While a menu of the engine is up, Fire is Enter
    /// (choose) and Use is Escape (back), so that the big buttons work the menus too.
    pub fn key(self, menu: bool) -> Option<u8> {
        Some(match self {
            Btn::Forward => key::UP,
            Btn::Back => key::DOWN,
            Btn::TurnLeft => key::LEFT,
            Btn::TurnRight => key::RIGHT,
            Btn::StrafeLeft => key::STRAFE_LEFT,
            Btn::StrafeRight => key::STRAFE_RIGHT,
            Btn::Fire if menu => key::ENTER,
            Btn::Fire => key::FIRE,
            Btn::Use if menu => key::BACKSPACE,
            Btn::Use => key::USE,
            Btn::Run => key::RUN,
            Btn::PrevWeapon => key::PREV_WEAPON,
            Btn::NextWeapon => key::NEXT_WEAPON,
            Btn::Map => key::MAP,
            Btn::Menu => key::ESCAPE,
            Btn::Enter => key::ENTER,
            Btn::Light => return None,
        })
    }

    fn label(self) -> &'static str {
        match self {
            Btn::Forward => "\u{25b6}",
            Btn::Back => "\u{25b6}",
            Btn::TurnLeft => "\u{25c0}",
            Btn::TurnRight => "\u{25b6}",
            Btn::StrafeLeft => "\u{25c0} STEP",
            Btn::StrafeRight => "STEP \u{25b6}",
            Btn::Fire => "FIRE",
            Btn::Use => "USE",
            Btn::Run => "RUN",
            Btn::PrevWeapon => "\u{25c0} GUN",
            Btn::NextWeapon => "GUN \u{25b6}",
            Btn::Map => "MAP",
            Btn::Menu => "MENU",
            Btn::Enter => "ENTER",
            Btn::Light => "LIGHT",
        }
    }
}

const TOP: i32 = PICTURE.y + PH as i32 + 16;
const ROW_H: i32 = 84;
const PAD_X: i32 = 24;
const PAD_Y: i32 = TOP + ROW_H + 28;
/// A cell of the direction pad.
const CELL: i32 = 124;

/// Where each button is.
pub fn area(b: Btn) -> Rect {
    let row = |i: i32| {
        let w = (PW as i32 - 4 * 8) / 5;
        Rect::new(PICTURE.x + i * (w + 8), TOP, w as u32, ROW_H as u32)
    };
    let cell =
        |c: i32, r: i32| Rect::new(PAD_X + c * CELL, PAD_Y + r * CELL, CELL as u32, CELL as u32);
    let right = PAD_X + 3 * CELL + 28;
    let rw = PICTURE.right() - right;
    match b {
        Btn::Menu => row(0),
        Btn::Map => row(1),
        Btn::PrevWeapon => row(2),
        Btn::NextWeapon => row(3),
        Btn::Light => row(4),
        Btn::Forward => cell(1, 0),
        Btn::Back => cell(1, 2),
        Btn::TurnLeft => cell(0, 1),
        Btn::TurnRight => cell(2, 1),
        Btn::Use => Rect::new(
            right,
            PAD_Y,
            (rw * 2 / 5 - 6) as u32,
            (2 * CELL - 12) as u32,
        ),
        Btn::Fire => Rect::new(
            right + rw * 2 / 5 + 6,
            PAD_Y,
            (rw - rw * 2 / 5 - 6) as u32,
            (2 * CELL - 12) as u32,
        ),
        Btn::StrafeLeft => Rect::new(
            right,
            PAD_Y + 2 * CELL,
            (rw / 2 - 6) as u32,
            (CELL - 4) as u32,
        ),
        Btn::StrafeRight => Rect::new(
            right + rw / 2 + 6,
            PAD_Y + 2 * CELL,
            (rw - rw / 2 - 6) as u32,
            (CELL - 4) as u32,
        ),
        Btn::Run => Rect::new(right, PAD_Y + 3 * CELL + 24, rw as u32, 96),
        Btn::Enter => Rect::new(PAD_X, PAD_Y + 3 * CELL + 24, (3 * CELL) as u32, 96),
    }
}

/// The buttons under a finger at (x, y). On the direction pad a corner holds both
/// directions beside it, and its middle holds nothing.
pub fn hit(x: i32, y: i32) -> u32 {
    let pad = Rect::new(PAD_X, PAD_Y, (3 * CELL) as u32, (3 * CELL) as u32);
    if pad.contains(x, y) {
        let (c, r) = ((x - PAD_X) / CELL, (y - PAD_Y) / CELL);
        let mut bits = 0;
        if r == 0 {
            bits |= Btn::Forward.bit();
        }
        if r == 2 {
            bits |= Btn::Back.bit();
        }
        if c == 0 {
            bits |= Btn::TurnLeft.bit();
        }
        if c == 2 {
            bits |= Btn::TurnRight.bit();
        }
        return bits;
    }
    ALL.iter()
        .filter(|b| !is_pad(**b) && grow(area(**b), 6).contains(x, y))
        .fold(0, |a, b| a | b.bit())
}

fn grow(r: Rect, by: i32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2 * by as u32, r.h + 2 * by as u32)
}

fn is_pad(b: Btn) -> bool {
    matches!(b, Btn::Forward | Btn::Back | Btn::TurnLeft | Btn::TurnRight)
}

/// Whether (x, y) is on the picture.
pub fn on_picture(x: i32, y: i32) -> bool {
    PICTURE.contains(x, y)
}

/// One button, down (black) or up (white with a black frame and a hard shadow).
fn draw_one(c: &mut Canvas, b: Btn, down: bool, lit: bool) {
    let r = area(b);
    // The shadow lies under the button: a button going down uncovers only shadow.
    c.fill_rect(Rect::new(r.x, r.y, r.w, r.h), PAPER);
    let (x, y, w, h) = (r.x, r.y, r.w as i32 - 6, r.h as i32 - 6);
    let (bx, by) = if down { (x + 6, y + 6) } else { (x, y) };
    c.fill_rect(Rect::new(x + 6, y + 6, w as u32, h as u32), INK);
    let face = Rect::new(bx, by, w as u32, h as u32);
    let (fill, ink) = if down || lit {
        (INK, PAPER)
    } else {
        (PAPER, INK)
    };
    c.fill_rect(face, INK);
    c.fill_rect(
        Rect::new(bx + 4, by + 4, (w - 8) as u32, (h - 8) as u32),
        fill,
    );
    let scale = if matches!(b, Btn::Fire) {
        6
    } else if r.h < 100 || r.w < 200 {
        3
    } else {
        4
    };
    if matches!(b, Btn::Forward | Btn::Back) {
        // The arrow, turned to point up or down.
        arrow(c, face, b == Btn::Forward, ink);
    } else {
        text::mid(c, b.label(), face, scale, ink);
    }
}

fn arrow(c: &mut Canvas, r: Rect, up: bool, ink: u8) {
    let (cx, cy) = (r.x + r.w as i32 / 2, r.y + r.h as i32 / 2);
    let s = 5;
    for i in 0..6 {
        let w = (2 * i + 1) * s;
        let y = if up {
            cy - 3 * s + i * s
        } else {
            cy + 2 * s - i * s
        };
        c.fill_rect(Rect::new(cx - w / 2, y, w as u32, s as u32), ink);
    }
}

/// The controls, all of them, with `down` held and `lit` (Run while it is on) shown.
pub fn draw_all(c: &mut Canvas, down: u32, run: bool) {
    c.fill_rect(
        Rect::new(
            0,
            PICTURE.bottom(),
            SW as u32,
            (SH - PICTURE.bottom()) as u32,
        ),
        PAPER,
    );
    for b in ALL {
        draw_one(c, b, down & b.bit() != 0, b == Btn::Run && run);
    }
    // The middle of the pad.
    let mid = Rect::new(
        PAD_X + CELL + 30,
        PAD_Y + CELL + 30,
        (CELL - 60) as u32,
        (CELL - 60) as u32,
    );
    c.fill_rect(mid, INK);
}

/// Redraw the buttons whose state changed; returns their areas.
pub fn redraw(c: &mut Canvas, was: (u32, bool), now: (u32, bool)) -> Vec<Rect> {
    let mut out = Vec::new();
    for b in ALL {
        let bit = b.bit();
        let lit = |s: (u32, bool)| b == Btn::Run && s.1;
        if (was.0 & bit != 0) != (now.0 & bit != 0) || lit(was) != lit(now) {
            draw_one(c, b, now.0 & bit != 0, lit(now));
            out.push(area(b));
        }
    }
    out
}

/// The strip above the picture and the frame around it.
pub fn draw_frame(c: &mut Canvas, title: &str) {
    c.fill_rect(Rect::new(0, 0, SW as u32, PICTURE.y as u32), PAPER);
    text::line(c, title, PICTURE.x + 4, 12, 3, INK);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_are_big_enough_and_do_not_overlap() {
        for a in ALL {
            let r = area(a);
            assert!(r.w >= 56 && r.h >= 56, "{a:?} {r:?}");
            assert!(
                r.x >= 0 && r.right() <= SW && r.y >= PICTURE.bottom() && r.bottom() <= SH,
                "{a:?} {r:?}"
            );
            for b in ALL {
                if a != b {
                    assert!(r.intersect(&area(b)).is_empty(), "{a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn the_pad_presses_two_directions_at_a_corner() {
        let f = area(Btn::Forward);
        assert_eq!(hit(f.x + 10, f.y + 10), Btn::Forward.bit());
        let corner = (area(Btn::TurnLeft).x + 10, area(Btn::Forward).y + 10);
        assert_eq!(
            hit(corner.0, corner.1),
            Btn::Forward.bit() | Btn::TurnLeft.bit()
        );
        let fire = area(Btn::Fire);
        assert_eq!(hit(fire.x + 50, fire.y + 50), Btn::Fire.bit());
        assert_eq!(hit(PICTURE.x + 100, PICTURE.y + 100), 0);
    }

    #[test]
    fn in_a_menu_the_big_buttons_choose_and_go_back() {
        assert_eq!(Btn::Fire.key(true), Some(key::ENTER));
        assert_eq!(Btn::Fire.key(false), Some(key::FIRE));
        assert_eq!(Btn::Light.key(false), None);
    }
}
