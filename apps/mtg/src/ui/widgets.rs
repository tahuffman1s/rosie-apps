//! Widgets drawn by hand: the player panel (upside down for the far side of the table),
//! the dice picture and mana symbols.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx, TextAlign, Widget};
use rosie_app::rosie_ui::Rect;

use super::Msg;
use crate::dice::Roll;
use crate::game::{Game, LETHAL_COMMANDER, LETHAL_POISON};
use crate::scryfall;

const ZERO: Rect = Rect::new(0, 0, 0, 0);

/// A sans style `px` pixels tall.
fn sized_px(px: f32, weight: u16) -> TextStyle {
    TextStyle::new(Family::Sans, px * 72.0 / DPI, weight, 1.0)
}

/// One line of text in the middle of `r`.
fn text_mid(cx: &mut Ctx, c: &mut Canvas, s: &str, st: &TextStyle, r: Rect) {
    let (_, h) = cx.text.measure(s, st, None, Some(1));
    let y = r.y + (r.h as i32 - h as i32) / 2;
    cx.text.draw(c, s, st, Rect::new(r.x, y, r.w, h), TextAlign::Center, Some(1));
}

// ---------------------------------------------------------------- player panel

/// Height of the counters strip at a panel's bottom edge.
const STRIP: u32 = 84;
/// Room for the player's name above the life total.
const NAME_H: u32 = 44;

/// A player's corner of the table: the life total (tap the left half for -1, the right half
/// for +1, hold for 5) over a strip of counters (tap for the player's sheet).
pub struct PlayerPanel {
    idx: usize,
    life: i32,
    chips: [(&'static str, u32, bool); 3],
    out: Option<&'static str>,
    flip: bool,
    r: Rect,
}

pub fn player_panel(game: &Game, idx: usize, flip: bool) -> PlayerPanel {
    let p = &game.players[idx];
    let cmd = game.worst_commander(idx);
    PlayerPanel {
        idx,
        life: p.life,
        chips: [("Poison", p.poison, p.poison >= LETHAL_POISON), ("Cmdr", cmd, cmd >= LETHAL_COMMANDER), ("Tax", p.casts * 2, false)],
        out: game.out(idx),
        flip,
        r: ZERO,
    }
}

impl PlayerPanel {
    fn main_h(&self) -> u32 {
        self.r.h.saturating_sub(STRIP)
    }

    /// Draw upright at (0, 0) of `c`, which is the panel's size.
    fn paint(&self, cx: &mut Ctx, c: &mut Canvas) {
        let (w, h, mh) = (self.r.w, self.r.h, self.main_h());
        if self.out.is_some() {
            c.fill_rounded(Rect::new(0, 0, w, h), RADIUS, FILL);
        }
        c.stroke_rounded(Rect::new(1, 1, w.saturating_sub(2), h.saturating_sub(2)), RADIUS, 3.0, INK);
        let name = match self.out {
            Some(why) => format!("Player {} \u{b7} {why}", self.idx + 1),
            None => format!("Player {}", self.idx + 1),
        };
        text_mid(cx, c, &name, &LABEL.color(INK_2), Rect::new(0, 8, w, NAME_H));

        // The life total, as large as the panel allows.
        let s = self.life.to_string();
        let per_char = match s.len() {
            0..=2 => 2.7,
            3 => 3.4,
            _ => 4.3,
        };
        let px = (w as f32 / per_char).min(mh.saturating_sub(NAME_H) as f32 * 0.72).max(24.0);
        let area = Rect::new(0, NAME_H as i32, w, mh.saturating_sub(NAME_H));
        text_mid(cx, c, &s, &sized_px(px, 700), area);

        // Minus and plus at the edges show where to tap.
        let cy = area.y as f32 + area.h as f32 / 2.0;
        let (arm, lw) = (16.0, 5.0);
        let (mx, px_) = (40.0, w as f32 - 40.0);
        c.line(mx - arm, cy, mx + arm, cy, lw, INK_2);
        c.line(px_ - arm, cy, px_ + arm, cy, lw, INK_2);
        c.line(px_, cy - arm, px_, cy + arm, lw, INK_2);

        // Counters.
        c.line(14.0, mh as f32, w as f32 - 14.0, mh as f32, 2.0, LINE);
        let cw = w / 3;
        for (i, (name, v, lethal)) in self.chips.iter().enumerate() {
            let cell = Rect::new((i as u32 * cw) as i32, mh as i32 + 2, cw, STRIP - 4);
            let st = if *v == 0 { LABEL.color(INK_3) } else { LABEL.weight(700) };
            if *lethal {
                let pill = Rect::new(cell.x + 8, cell.y + 14, cw.saturating_sub(16), STRIP - 32);
                c.fill_rounded(pill, 22.0, INK);
                text_mid(cx, c, &format!("{name} {v}"), &st.color(PAPER), cell);
            } else {
                text_mid(cx, c, &format!("{name} {v}"), &st, cell);
            }
            if i > 0 {
                c.line(cell.x as f32, mh as f32 + 20.0, cell.x as f32, (mh + STRIP) as f32 - 20.0, 1.0, LINE);
            }
        }
    }

    /// A point of the screen in the panel's own (upright) coordinates.
    fn local(&self, x: i32, y: i32) -> Option<(i32, i32)> {
        if !self.r.contains(x, y) {
            return None;
        }
        let (lx, ly) = (x - self.r.x, y - self.r.y);
        Some(if self.flip { (self.r.w as i32 - 1 - lx, self.r.h as i32 - 1 - ly) } else { (lx, ly) })
    }

    /// A rectangle in the panel's coordinates, on the screen.
    fn on_screen(&self, l: Rect) -> Rect {
        if self.flip {
            Rect::new(self.r.x + self.r.w as i32 - l.x - l.w as i32, self.r.y + self.r.h as i32 - l.y - l.h as i32, l.w, l.h)
        } else {
            Rect::new(self.r.x + l.x, self.r.y + l.y, l.w, l.h)
        }
    }

    /// Which half of the life area a point is in: -1 left, +1 right.
    fn half(&self, lx: i32, ly: i32) -> Option<(i32, Rect)> {
        let (half, mh) = (self.r.w / 2, self.main_h());
        if ly >= mh as i32 {
            None
        } else if lx < half as i32 {
            Some((-1, Rect::new(0, 0, half, mh)))
        } else {
            Some((1, Rect::new(half as i32, 0, self.r.w - half, mh)))
        }
    }
}

impl Widget<Msg> for PlayerPanel {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, max_h)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let r = self.r;
        if r.is_empty() || r.x < 0 || r.y < 0 || r.right() > c.width as i32 || r.bottom() > c.height as i32 {
            return;
        }
        let mut off = Canvas::new(r.w, r.h);
        self.paint(cx, &mut off);
        let (w, cw) = (r.w as usize, c.width as usize);
        for y in 0..r.h as usize {
            let src = &off.pixels[y * w..(y + 1) * w];
            let dy = r.y as usize + if self.flip { r.h as usize - 1 - y } else { y };
            let dst = &mut c.pixels[dy * cw + r.x as usize..dy * cw + r.x as usize + w];
            if self.flip {
                dst.iter_mut().zip(src.iter().rev()).for_each(|(d, s)| *d = *s);
            } else {
                dst.copy_from_slice(src);
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(Msg, Rect)> {
        let (lx, ly) = self.local(x, y)?;
        Some(match self.half(lx, ly) {
            Some((d, area)) => (Msg::Life(self.idx, d), self.on_screen(area)),
            None => (Msg::OpenPlayer(self.idx), self.on_screen(Rect::new(0, self.main_h() as i32, self.r.w, STRIP))),
        })
    }
    fn long_press(&self, x: i32, y: i32) -> Option<Msg> {
        let (lx, ly) = self.local(x, y)?;
        self.half(lx, ly).map(|(d, _)| Msg::Life(self.idx, d * 5))
    }
}

// ---------------------------------------------------------------- dice

pub const DICE_H: u32 = 300;

/// The last roll as a picture: die faces with pips, a d20, a coin.
pub struct DiceView {
    roll: Option<Roll>,
    r: Rect,
}

pub fn dice_view(roll: Option<Roll>) -> DiceView {
    DiceView { roll, r: ZERO }
}

fn die(c: &mut Canvas, x: f32, y: f32, size: f32, v: u8) {
    let r = Rect::new(x as i32, y as i32, size as u32, size as u32);
    c.fill_rounded(r, size * 0.16, PAPER);
    c.stroke_rounded(r, size * 0.16, 5.0, INK);
    let at = |i: u8| x + size * [0.27, 0.5, 0.73][i as usize];
    let pips: &[(u8, u8)] = match v {
        1 => &[(1, 1)],
        2 => &[(0, 0), (2, 2)],
        3 => &[(0, 0), (1, 1), (2, 2)],
        4 => &[(0, 0), (2, 0), (0, 2), (2, 2)],
        5 => &[(0, 0), (2, 0), (1, 1), (0, 2), (2, 2)],
        _ => &[(0, 0), (2, 0), (0, 1), (2, 1), (0, 2), (2, 2)],
    };
    for (px, py) in pips {
        c.fill_circle(at(*px), y + size * [0.27, 0.5, 0.73][*py as usize], size * 0.085, INK);
    }
}

/// A d20 seen face on: a hexagon around the top face.
fn d20(cx: &mut Ctx, c: &mut Canvas, mx: f32, my: f32, rad: f32, v: u8) {
    let pt = |deg: f32, k: f32| {
        let a = deg.to_radians();
        (mx + rad * k * a.cos(), my + rad * k * a.sin())
    };
    let hex: Vec<(f32, f32)> = (0..6).map(|i| pt(-90.0 + 60.0 * i as f32, 1.0)).collect();
    let tri: Vec<(f32, f32)> = (0..3).map(|i| pt(-90.0 + 120.0 * i as f32, 0.62)).collect();
    for i in 0..6 {
        let (a, b) = (hex[i], hex[(i + 1) % 6]);
        c.line(a.0, a.1, b.0, b.1, 5.0, INK);
    }
    for i in 0..3 {
        let (a, b) = (tri[i], tri[(i + 1) % 3]);
        c.line(a.0, a.1, b.0, b.1, 3.0, INK);
        // Each corner of the top face meets three corners of the outline.
        for k in [5, 0, 1] {
            let h = hex[(i * 2 + k) % 6];
            c.line(a.0, a.1, h.0, h.1, 2.0, INK_2);
        }
    }
    let box_ = Rect::new((mx - rad) as i32, (my - rad * 0.45) as i32, (rad * 2.0) as u32, (rad * 0.8) as u32);
    text_mid(cx, c, &v.to_string(), &sized_px(rad * 0.5, 700), box_);
}

impl<M> Widget<M> for DiceView {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, DICE_H.min(max_h))
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let r = self.r;
        let (mx, my) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
        let size = (r.h as f32 - 40.0).clamp(60.0, 240.0);
        match self.roll {
            None => text_mid(cx, c, "Pick what to roll", &BODY.color(INK_3), r),
            Some(Roll::D6(a)) => die(c, mx - size / 2.0, my - size / 2.0, size, a),
            Some(Roll::TwoD6(a, b)) => {
                die(c, mx - size - 20.0, my - size / 2.0, size, a);
                die(c, mx + 20.0, my - size / 2.0, size, b);
            }
            Some(Roll::D20(v)) => d20(cx, c, mx, my, size * 0.58, v),
            Some(Roll::Coin(heads)) => {
                let rad = size / 2.0;
                c.stroke_circle(mx, my, rad, 5.0, INK);
                c.stroke_circle(mx, my, rad - 14.0, 2.0, INK_2);
                text_mid(cx, c, if heads { "Heads" } else { "Tails" }, &DISPLAY, r);
            }
            Some(Roll::Player(p)) => {
                let pill = Rect::new((mx - 230.0) as i32, (my - 70.0) as i32, 460, 140);
                c.stroke_rounded(pill, 70.0, 5.0, INK);
                text_mid(cx, c, &format!("Player {}", p + 1), &DISPLAY, r);
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

// ---------------------------------------------------------------- mana cost

/// A mana cost as round symbols: "{2}{W}{U}" is three circles.
pub struct ManaCost {
    syms: Vec<String>,
    d: u32,
    r: Rect,
}

pub fn mana_cost(cost: &str) -> ManaCost {
    ManaCost { syms: scryfall::symbols(cost).into_iter().map(String::from).collect(), d: 38, r: ZERO }
}

impl<M> Widget<M> for ManaCost {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        let n = self.syms.len() as u32;
        ((n * (self.d + 6)).saturating_sub(6).min(max_w), self.d)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let d = self.d as f32;
        let y = self.r.y + (self.r.h as i32 - self.d as i32) / 2;
        for (i, s) in self.syms.iter().enumerate() {
            let x = self.r.x + (i as u32 * (self.d + 6)) as i32;
            if x + self.d as i32 > self.r.right() {
                break;
            }
            let (mx, my) = (x as f32 + d / 2.0, y as f32 + d / 2.0);
            c.fill_circle(mx, my, d / 2.0, FILL);
            c.stroke_circle(mx, my, d / 2.0 - 1.0, 2.0, INK_2);
            let px = if s.chars().count() > 1 { d * 0.36 } else { d * 0.58 };
            text_mid(cx, c, s, &sized_px(px, 700), Rect::new(x, y + 2, self.d, self.d));
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
}
