//! The screen while playing: hearts and score at the top, the island on nearly all of it,
//! and a strip with the ink and the page's corner below. The island itself is the control.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::{INK, PAPER};
use rosie_app::rosie_ui::Rect;

use crate::raster::{H, W};
use crate::text;

/// The panel.
pub const SW: i32 = 825;
pub const SH: i32 = 1200;
/// Below the strip Rosie keeps for its quick settings (the top 40 dots).
pub const HUD: Rect = Rect::new(12, 46, W as u32, 46);
pub const PICTURE: Rect = Rect::new((SW - W as i32) / 2, 98, W as u32, H as u32);
/// The strip under the picture.
pub const STRIP: Rect = Rect::new(0, 1058, SW as u32, 142);
/// What a menu covers: the strip and the lower part of the picture.
pub const MENU: Rect = Rect::new(0, 698, SW as u32, 502);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Btn {
    Pause,
    Turn,
}

pub const ALL: [Btn; 2] = [Btn::Pause, Btn::Turn];
/// The ink that is left.
const BAR: Rect = Rect::new(172, 1076, 376, 106);

pub fn area(b: Btn) -> Rect {
    match b {
        Btn::Pause => Rect::new(12, 1076, 142, 106),
        Btn::Turn => Rect::new(566, 1076, 246, 106),
    }
}

/// The button under a finger. They reach down to the edge of the screen.
pub fn hit(x: i32, y: i32) -> Option<Btn> {
    ALL.into_iter().find(|b| {
        let r = area(*b);
        Rect::new(r.x - 9, r.y - 8, r.w + 18, r.h + 32).contains(x, y)
    })
}

/// What the strip shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// Buttons held, a bit each.
    pub down: u8,
    /// The ink, and what of it the line being drawn will take, in fortieths.
    pub ink: u8,
    pub takes: u8,
    /// The page can be turned.
    pub turn: bool,
}

/// A plate with a frame and a hard shadow; held, it lies in its shadow and is black.
pub fn button(c: &mut Canvas, r: Rect, label: &str, scale: i32, down: bool) {
    c.fill_rect(r, PAPER);
    let (w, h) = (r.w - 6, r.h - 6);
    c.fill_rect(Rect::new(r.x + 6, r.y + 6, w, h), INK);
    let face = if down {
        Rect::new(r.x + 6, r.y + 6, w, h)
    } else {
        Rect::new(r.x, r.y, w, h)
    };
    c.fill_rect(face, INK);
    let (fill, ink) = if down { (INK, PAPER) } else { (PAPER, INK) };
    c.fill_rect(Rect::new(face.x + 4, face.y + 4, w - 8, h - 8), fill);
    text::mid(c, label, face, scale, ink);
}

/// The page's corner, with its ear folded up; flat while it cannot be turned.
fn corner(c: &mut Canvas, r: Rect, down: bool, ready: bool) {
    c.fill_rect(r, PAPER);
    let (fill, ink) = if down { (INK, PAPER) } else { (PAPER, INK) };
    let ear = if ready { 48 } else { 0 };
    for y in 0..r.h as i32 {
        // The ear is cut off the lower right corner, slanting.
        let cut = (y - (r.h as i32 - ear)).max(0);
        let w = r.w as i32 - cut;
        let edge = !(4..r.h as i32 - 4).contains(&y);
        c.fill_rect(Rect::new(r.x, r.y + y, w as u32, 1), INK);
        if !edge {
            c.fill_rect(Rect::new(r.x + 4, r.y + y, (w - 8) as u32, 1), fill);
        }
        if cut > 0 {
            // The fold: the back of the sheet, lying on it.
            let x = r.x + r.w as i32 - ear;
            c.fill_rect(Rect::new(x, r.y + y, (ear - cut).max(1) as u32, 1), INK);
        }
    }
    let l = Rect::new(r.x, r.y, r.w - ear as u32 / 2, r.h);
    if ready || down {
        text::mid(c, "TURN", l, 6, ink);
    } else {
        text::mid(c, "...", l, 6, ink);
    }
}

fn ink_bar(c: &mut Canvas, l: Look) {
    c.fill_rect(BAR, INK);
    let inner = Rect::new(BAR.x + 4, BAR.y + 4, BAR.w - 8, BAR.h - 8);
    c.fill_rect(inner, PAPER);
    let at = |k: u8| inner.w * k.min(40) as u32 / 40;
    let (all, stays) = (at(l.ink), at(l.ink.saturating_sub(l.takes)));
    c.fill_rect(Rect::new(inner.x, inner.y, stays, inner.h), INK);
    // What the line takes is hatched.
    let mut x = stays;
    while x + 3 <= all {
        c.fill_rect(Rect::new(inner.x + x as i32, inner.y, 3, inner.h), INK);
        x += 8;
    }
    // The word on a plate of its own, whatever is behind it.
    let w = text::width("INK", 4) as u32 + 24;
    let plate = Rect::new(BAR.x + (BAR.w - w) as i32 / 2, BAR.y + 30, w, 46);
    c.fill_rect(plate, PAPER);
    text::mid(c, "INK", plate, 4, INK);
}

fn draw_one(c: &mut Canvas, b: Btn, l: Look) {
    let down = l.down & (1 << b as u8) != 0;
    match b {
        Btn::Pause => {
            let r = area(b);
            button(c, r, "", 1, down);
            let ink = if down { PAPER } else { INK };
            for x in [-20, 8] {
                let bar = Rect::new(r.x + r.w as i32 / 2 - 3 + x, r.y + 30, 14, 42);
                c.fill_rect(bar, ink);
            }
        }
        Btn::Turn => corner(c, area(b), down, l.turn),
    }
}

/// All of the strip.
pub fn draw_all(c: &mut Canvas, l: Look) {
    c.fill_rect(STRIP, PAPER);
    ink_bar(c, l);
    for b in ALL {
        draw_one(c, b, l);
    }
}

/// Redraw what looks different; returns the areas.
pub fn redraw(c: &mut Canvas, was: Look, now: Look) -> Vec<Rect> {
    let mut out = Vec::new();
    for b in ALL {
        let turn = b == Btn::Turn && was.turn != now.turn;
        if (was.down ^ now.down) & (1 << b as u8) != 0 || turn {
            draw_one(c, b, now);
            out.push(area(b));
        }
    }
    if (was.ink, was.takes) != (now.ink, now.takes) {
        ink_bar(c, now);
        out.push(BAR);
    }
    out
}

/// What the strip above the picture shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hud {
    pub hp: i32,
    pub most_hp: i32,
    pub floor: u32,
    pub score: u32,
}

/// Draw what is different in the strip; returns the areas.
pub fn hud(c: &mut Canvas, was: Option<Hud>, now: Hud) -> Vec<Rect> {
    let mut out = Vec::new();
    let new = |f: fn(&Hud) -> (i64, i64)| was.is_none_or(|w| f(&w) != f(&now));
    if new(|h| (h.hp as i64, h.most_hp as i64)) {
        let r = Rect::new(HUD.x, HUD.y, 350, HUD.h);
        c.fill_rect(r, PAPER);
        for i in 0..now.most_hp {
            // Lost hearts are small and hollow.
            let x = r.x + i * 34;
            if i < now.hp {
                text::line(c, "\u{2665}", x, r.y + 6, 5, INK);
            } else {
                c.fill_rect(Rect::new(x + 9, r.y + 18, 14, 14), INK);
                c.fill_rect(Rect::new(x + 12, r.y + 21, 8, 8), PAPER);
            }
        }
        out.push(r);
    }
    if new(|h| (h.floor as i64, 0)) {
        let r = Rect::new(HUD.x + 354, HUD.y, 200, HUD.h);
        c.fill_rect(r, PAPER);
        text::mid(c, &format!("FLOOR {}", now.floor), r, 4, INK);
        out.push(r);
    }
    if new(|h| (h.score as i64, 0)) {
        let r = Rect::new(HUD.x + 560, HUD.y, 240, HUD.h);
        c.fill_rect(r, PAPER);
        let s = now.score.to_string();
        text::line(c, &s, r.right() - text::width(&s, 5) - 4, r.y + 6, 5, INK);
        out.push(r);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_are_on_the_screen_and_off_the_island() {
        for a in ALL {
            let r = area(a);
            assert!(r.x >= 0 && r.right() <= SW && r.bottom() <= SH);
            assert!(r.intersect(&PICTURE).is_empty() && r.intersect(&BAR).is_empty());
            assert_eq!(hit(r.x + 40, r.y + 40), Some(a));
            assert_eq!(hit(r.x + 40, SH - 1), Some(a));
        }
        assert_eq!(hit(PICTURE.x + 300, PICTURE.bottom() - 1), None);
    }
}
