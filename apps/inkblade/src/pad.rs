//! The screen while playing: hearts and score at the top, the picture, the controls.
//!
//! Everything is black and white, so that a button goes to the panel in its quickest mode
//! and alone. The stick is not drawn moving: a thumb lies on it, and the panel has better
//! things to do.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::{INK, PAPER};
use rosie_app::rosie_ui::Rect;

use crate::math::{v2, V2};
use crate::raster::{H, W};
use crate::text;

/// The panel.
pub const SW: i32 = 825;
pub const SH: i32 = 1200;
/// Below the strip Rosie keeps for its quick settings (the top 40 dots).
pub const HUD: Rect = Rect::new(12, 46, W as u32, 46);
pub const PICTURE: Rect = Rect::new((SW - W as i32) / 2, 98, W as u32, H as u32);
/// The part of the screen under the picture.
pub const BELOW: Rect = Rect::new(
    0,
    PICTURE.y + H as i32,
    SW as u32,
    (SH - PICTURE.y - H as i32) as u32,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Btn {
    Slash,
    Dash,
    Burst,
    Pause,
}

pub const ALL: [Btn; 4] = [Btn::Slash, Btn::Dash, Btn::Burst, Btn::Pause];

/// The stick: its middle (for the right-handed) and how far out its ring is drawn.
const STICK: (i32, i32) = (212, 892);
const RING: i32 = 176;
/// How far a finger moves for full speed.
const FULL: f32 = 58.0;
/// A finger this near to where it went down asks for nothing.
const STILL: f32 = 14.0;
/// Farther out than this the middle comes along, so that turning back is quick.
const TRAIL: f32 = 92.0;

/// Which hand has the stick, and what the buttons show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub left_handed: bool,
    /// Buttons held.
    pub down: u8,
    /// The burst's ink, in tenths.
    pub ink: u8,
}

impl Btn {
    pub fn bit(self) -> u8 {
        1 << self as u8
    }
}

fn mirror(r: Rect, left_handed: bool) -> Rect {
    if left_handed {
        Rect::new(SW - r.right(), r.y, r.w, r.h)
    } else {
        r
    }
}

pub fn area(b: Btn, left_handed: bool) -> Rect {
    let r = match b {
        Btn::Slash => Rect::new(452, 676, 360, 206),
        Btn::Dash => Rect::new(452, 898, 360, 152),
        Btn::Burst => Rect::new(452, 1066, 360, 116),
        Btn::Pause => Rect::new(12, 1098, 168, 84),
    };
    mirror(r, left_handed)
}

/// The part of the screen where a finger takes the stick.
pub fn on_stick(x: i32, y: i32, left_handed: bool) -> bool {
    mirror(Rect::new(0, 664, 438, 428), left_handed).contains(x, y)
}

/// The button under a finger. They reach a little beyond their edges.
pub fn hit(x: i32, y: i32, left_handed: bool) -> Option<Btn> {
    ALL.into_iter().find(|b| {
        let r = area(*b, left_handed);
        Rect::new(r.x - 13, r.y - 8, r.w + 26, r.h + 16).contains(x, y)
    })
}

/// A finger on the stick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stick {
    mid: (f32, f32),
    at: (f32, f32),
}

impl Stick {
    /// The finger goes down. Out on the ring it asks for that way at once; near the
    /// middle, for nothing yet.
    pub fn down(x: i32, y: i32, left_handed: bool) -> Stick {
        let cx = if left_handed { SW - STICK.0 } else { STICK.0 };
        let mut s = Stick {
            mid: (cx as f32, STICK.1 as f32),
            at: (x as f32, y as f32),
        };
        if (s.at.0 - s.mid.0).hypot(s.at.1 - s.mid.1) < FULL {
            s.mid = s.at;
        }
        s.trail();
        s
    }

    pub fn move_to(&mut self, x: i32, y: i32) {
        self.at = (x as f32, y as f32);
        self.trail();
    }

    fn trail(&mut self) {
        let (dx, dy) = (self.at.0 - self.mid.0, self.at.1 - self.mid.1);
        let d = dx.hypot(dy);
        if d > TRAIL {
            let k = 1.0 - TRAIL / d;
            self.mid = (self.mid.0 + dx * k, self.mid.1 + dy * k);
        }
    }

    /// The way asked for, at most 1 long.
    pub fn way(&self) -> V2 {
        let d = v2(self.at.0 - self.mid.0, self.mid.1 - self.at.1);
        let l = d.len();
        if l < STILL {
            return V2::default();
        }
        d.unit() * ((l - STILL) / (FULL - STILL)).clamp(0.3, 1.0)
    }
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

fn draw_one(c: &mut Canvas, b: Btn, l: Look) {
    let r = area(b, l.left_handed);
    let down = l.down & b.bit() != 0;
    match b {
        Btn::Slash => button(c, r, "SLASH", 8, down),
        Btn::Dash => button(c, r, "DASH", 6, down),
        Btn::Pause => button(c, r, "PAUSE", 3, down),
        Btn::Burst => {
            let ready = l.ink >= 10;
            button(c, r, "", 1, down);
            if down {
                return text::mid(c, "BURST", r, 5, PAPER);
            }
            // It fills from the left; full, it is black with a white name.
            let inner = Rect::new(r.x + 4, r.y + 4, r.w - 14, r.h - 14);
            if ready {
                c.fill_rect(inner, INK);
                text::mid(c, "\u{2605} BURST \u{2605}", inner, 5, PAPER);
            } else {
                let bar = Rect::new(inner.x + 14, inner.bottom() - 26, inner.w - 28, 16);
                c.fill_rect(bar, INK);
                let w = (bar.w - 6) * (10 - l.ink as u32) / 10;
                c.fill_rect(
                    Rect::new(bar.right() - 3 - w as i32, bar.y + 3, w, 10),
                    PAPER,
                );
                let name = Rect::new(inner.x, inner.y, inner.w, inner.h - 26);
                text::mid(c, "BURST", name, 5, INK);
            }
        }
    }
}

/// All the controls.
pub fn draw_all(c: &mut Canvas, l: Look) {
    c.fill_rect(BELOW, PAPER);
    let cx = if l.left_handed { SW - STICK.0 } else { STICK.0 };
    // The ring, of short bars, and four arrows.
    for k in 0..48 {
        let (s, co) = (k as f32 * std::f32::consts::TAU / 48.0).sin_cos();
        let (x, y) = (
            cx + (s * RING as f32) as i32,
            STICK.1 + (co * RING as f32) as i32,
        );
        c.fill_rect(Rect::new(x - 4, y - 4, 8, 8), INK);
    }
    for i in 0..9i32 {
        let (w, s) = ((2 * i + 1) * 4, 4);
        let far = 140 - i * s;
        c.fill_rect(
            Rect::new(cx - w / 2, STICK.1 - far, w as u32, s as u32),
            INK,
        );
        c.fill_rect(
            Rect::new(cx - w / 2, STICK.1 + far, w as u32, s as u32),
            INK,
        );
        c.fill_rect(
            Rect::new(cx - far, STICK.1 - w / 2, s as u32, w as u32),
            INK,
        );
        c.fill_rect(
            Rect::new(cx + far, STICK.1 - w / 2, s as u32, w as u32),
            INK,
        );
    }
    c.fill_rect(Rect::new(cx - 22, STICK.1 - 22, 44, 44), INK);
    c.fill_rect(Rect::new(cx - 14, STICK.1 - 14, 28, 28), PAPER);
    for b in ALL {
        draw_one(c, b, l);
    }
}

/// Redraw the buttons that look different; returns their areas.
pub fn redraw(c: &mut Canvas, was: Look, now: Look) -> Vec<Rect> {
    let mut out = Vec::new();
    for b in ALL {
        if (was.down ^ now.down) & b.bit() != 0 || b == Btn::Burst && was.ink != now.ink {
            draw_one(c, b, now);
            out.push(area(b, now.left_handed));
        }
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
    fn buttons_are_on_the_screen_and_apart_for_both_hands() {
        for left in [false, true] {
            for a in ALL {
                let r = area(a, left);
                assert!(r.x >= 0 && r.right() <= SW && r.bottom() <= SH && r.y >= BELOW.y);
                assert!(r.w >= 80 && r.h >= 80);
                assert_eq!(hit(r.x + 40, r.y + 40, left), Some(a));
                assert!(!on_stick(r.x + r.w as i32 / 2, r.y + r.h as i32 / 2, left));
                for b in ALL {
                    assert!(a == b || r.intersect(&area(b, left)).is_empty());
                }
            }
        }
    }

    #[test]
    fn the_stick_goes_where_the_finger_goes() {
        let mut s = Stick::down(STICK.0, STICK.1, false);
        assert_eq!(s.way(), V2::default());
        s.move_to(STICK.0 + 80, STICK.1);
        assert!(s.way().x > 0.99);
        // Far out, then a little back: it turns round at once.
        s.move_to(STICK.0 + 200, STICK.1);
        s.move_to(STICK.0 + 60, STICK.1);
        assert!(s.way().x < -0.6, "{:?}", s.way());
        // Down on the ring's upper edge: up at once.
        assert!(Stick::down(STICK.0, STICK.1 - 150, false).way().z > 0.99);
    }
}
