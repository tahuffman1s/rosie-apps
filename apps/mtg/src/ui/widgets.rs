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

/// Pictures of mana symbols by their text ("W", "2/U", "T"), filled in as they arrive.
pub type Symbols = std::rc::Rc<
    std::cell::RefCell<
        std::collections::HashMap<String, std::rc::Rc<rosie_app::rosie_ui::canvas::GreyImage>>,
    >,
>;

/// A symbol `d` px across at (x, y): Scryfall's picture when it is there, else its letters in a circle.
fn draw_symbol(cx: &mut Ctx, c: &mut Canvas, syms: &Symbols, s: &str, x: i32, y: i32, d: u32) {
    let (mx, my, rad) = (
        x as f32 + d as f32 / 2.0,
        y as f32 + d as f32 / 2.0,
        d as f32 / 2.0,
    );
    if let Some(img) = syms.borrow().get(s) {
        c.draw_image_rounded(img, Rect::new(x, y, d, d), rad);
        c.stroke_circle(mx, my, rad - 0.5, 1.5, INK_2);
        return;
    }
    c.fill_circle(mx, my, rad, FILL);
    c.stroke_circle(mx, my, rad - 1.0, if d > 30 { 2.0 } else { 1.5 }, INK_2);
    let k = if s.chars().count() > 1 { 0.36 } else { 0.58 };
    text_mid(
        cx,
        c,
        s,
        &sized_px(d as f32 * k, 700),
        Rect::new(x, y + 1 + d as i32 / 20, d, d),
    );
}

/// A sans style `px` pixels tall.
fn sized_px(px: f32, weight: u16) -> TextStyle {
    TextStyle::new(Family::Sans, px * 72.0 / DPI, weight, 1.0)
}

/// One line of text in the middle of `r`.
fn text_mid(cx: &mut Ctx, c: &mut Canvas, s: &str, st: &TextStyle, r: Rect) {
    let (_, h) = cx.text.measure(s, st, None, Some(1));
    let y = r.y + (r.h as i32 - h as i32) / 2;
    cx.text.draw(
        c,
        s,
        st,
        Rect::new(r.x, y, r.w, h),
        TextAlign::Center,
        Some(1),
    );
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
    /// Life gained or lost in the last few seconds.
    delta: Option<i32>,
    flip: bool,
    r: Rect,
}

pub fn player_panel(game: &Game, idx: usize, flip: bool, delta: Option<i32>) -> PlayerPanel {
    let p = &game.players[idx];
    let cmd = game.worst_commander(idx);
    PlayerPanel {
        idx,
        life: p.life,
        chips: [
            ("Poison", p.poison, p.poison >= LETHAL_POISON),
            ("Cmdr", cmd, cmd >= LETHAL_COMMANDER),
            ("Tax", p.casts * 2, false),
        ],
        out: game.out(idx),
        delta,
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
        c.stroke_rounded(
            Rect::new(1, 1, w.saturating_sub(2), h.saturating_sub(2)),
            RADIUS,
            3.0,
            INK,
        );
        let name = match self.out {
            Some(why) => format!("Player {} \u{b7} {why}", self.idx + 1),
            None => format!("Player {}", self.idx + 1),
        };
        text_mid(
            cx,
            c,
            &name,
            &LABEL.color(INK_2),
            Rect::new(0, 8, w, NAME_H),
        );

        // The life total, as large as the panel allows.
        let s = self.life.to_string();
        let per_char = match s.len() {
            0..=2 => 2.7,
            3 => 3.4,
            _ => 4.3,
        };
        let px = (w as f32 / per_char)
            .min(mh.saturating_sub(NAME_H) as f32 * 0.72)
            .max(24.0);
        let area = Rect::new(0, NAME_H as i32, w, mh.saturating_sub(NAME_H));
        text_mid(cx, c, &s, &sized_px(px, 700), area);
        if let Some(d) = self.delta.filter(|d| *d != 0) {
            let t = if d < 0 {
                format!("\u{2212}{}", -d)
            } else {
                format!("+{d}")
            };
            let pill = Rect::new(w as i32 - 122, 10, 108, 40);
            c.fill_rounded(pill, 20.0, INK);
            text_mid(cx, c, &t, &TITLE.weight(700).color(PAPER), pill);
        }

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
            let st = if *v == 0 {
                LABEL.color(INK_3)
            } else {
                LABEL.weight(700)
            };
            if *lethal {
                let pill = Rect::new(cell.x + 8, cell.y + 14, cw.saturating_sub(16), STRIP - 32);
                c.fill_rounded(pill, 22.0, INK);
                text_mid(cx, c, &format!("{name} {v}"), &st.color(PAPER), cell);
            } else {
                text_mid(cx, c, &format!("{name} {v}"), &st, cell);
            }
            if i > 0 {
                c.line(
                    cell.x as f32,
                    mh as f32 + 20.0,
                    cell.x as f32,
                    (mh + STRIP) as f32 - 20.0,
                    1.0,
                    LINE,
                );
            }
        }
    }

    /// A point of the screen in the panel's own (upright) coordinates.
    fn local(&self, x: i32, y: i32) -> Option<(i32, i32)> {
        if !self.r.contains(x, y) {
            return None;
        }
        let (lx, ly) = (x - self.r.x, y - self.r.y);
        Some(if self.flip {
            (self.r.w as i32 - 1 - lx, self.r.h as i32 - 1 - ly)
        } else {
            (lx, ly)
        })
    }

    /// A rectangle in the panel's coordinates, on the screen.
    fn on_screen(&self, l: Rect) -> Rect {
        if self.flip {
            Rect::new(
                self.r.x + self.r.w as i32 - l.x - l.w as i32,
                self.r.y + self.r.h as i32 - l.y - l.h as i32,
                l.w,
                l.h,
            )
        } else {
            Rect::new(self.r.x + l.x, self.r.y + l.y, l.w, l.h)
        }
    }

    /// The square around the minus (`d` < 0) or plus sign: what answers a touch. Small and
    /// clear of the number, so the quick inversion never runs through the big digits.
    fn sign(&self, d: i32) -> Rect {
        let mh = self.main_h();
        let cy = NAME_H as i32 + mh.saturating_sub(NAME_H) as i32 / 2;
        let cx = if d < 0 { 40 } else { self.r.w as i32 - 40 };
        Rect::new(cx - 32, cy - 32, 64, 64)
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
        if r.is_empty()
            || r.x < 0
            || r.y < 0
            || r.right() > c.width as i32
            || r.bottom() > c.height as i32
        {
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
                dst.iter_mut()
                    .zip(src.iter().rev())
                    .for_each(|(d, s)| *d = *s);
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
            Some((d, _)) => (Msg::Life(self.idx, d), self.on_screen(self.sign(d))),
            None => (
                Msg::OpenPlayer(self.idx),
                self.on_screen(Rect::new(0, self.main_h() as i32, self.r.w, STRIP)),
            ),
        })
    }
    fn long_press(&self, x: i32, y: i32) -> Option<Msg> {
        let (lx, ly) = self.local(x, y)?;
        self.half(lx, ly).map(|(d, _)| Msg::Life(self.idx, d * 5))
    }
}

// ---------------------------------------------------------------- dice

pub const DICE_H: u32 = 280;

/// The last roll as a picture: die faces with pips, shapes for the other dice, a coin.
pub struct DiceView {
    roll: Option<Roll>,
    r: Rect,
}

pub fn dice_view(roll: Option<Roll>) -> DiceView {
    DiceView { roll, r: ZERO }
}

fn pips(c: &mut Canvas, x: f32, y: f32, size: f32, v: u8) {
    let r = Rect::new(x as i32, y as i32, size as u32, size as u32);
    let lw = (size / 44.0).clamp(2.5, 5.0);
    c.fill_rounded(r, size * 0.16, PAPER);
    c.stroke_rounded(r, size * 0.16, lw, INK);
    let at = |i: u8| x + size * [0.27, 0.5, 0.73][i as usize];
    let spots: &[(u8, u8)] = match v {
        1 => &[(1, 1)],
        2 => &[(0, 0), (2, 2)],
        3 => &[(0, 0), (1, 1), (2, 2)],
        4 => &[(0, 0), (2, 0), (0, 2), (2, 2)],
        5 => &[(0, 0), (2, 0), (1, 1), (0, 2), (2, 2)],
        _ => &[(0, 0), (2, 0), (0, 1), (2, 1), (0, 2), (2, 2)],
    };
    for (px, py) in spots {
        c.fill_circle(
            at(*px),
            y + size * [0.27, 0.5, 0.73][*py as usize],
            size * 0.085,
            INK,
        );
    }
}

fn outline(c: &mut Canvas, pts: &[(f32, f32)], lw: f32, grey: u8) {
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        c.line(a.0, a.1, b.0, b.1, lw, grey);
    }
}

/// A die that is not a d6, seen face on, with its number: the outline tells the dice apart.
fn shape(cx: &mut Ctx, c: &mut Canvas, mx: f32, my: f32, rad: f32, sides: u8, v: u8) {
    let lw = (rad / 22.0).clamp(2.5, 5.0);
    let pt = |deg: f32, k: f32| {
        let a = deg.to_radians();
        (mx + rad * k * a.cos(), my + rad * k * a.sin())
    };
    let ring = |n: usize, k: f32| -> Vec<(f32, f32)> {
        (0..n)
            .map(|i| pt(-90.0 + 360.0 / n as f32 * i as f32, k))
            .collect()
    };
    let mut drop = 0.0;
    match sides {
        4 => {
            outline(c, &ring(3, 1.0), lw, INK);
            drop = rad * 0.16;
        }
        8 => {
            let o = ring(4, 1.0);
            outline(c, &o, lw, INK);
            let low = pt(90.0, 0.5);
            for p in [o[1], o[3]] {
                c.line(p.0, p.1, low.0, low.1, lw * 0.5, INK_2);
            }
            drop = -rad * 0.12;
        }
        10 => {
            let o = [pt(-90.0, 1.0), pt(-8.0, 0.9), pt(90.0, 1.0), pt(188.0, 0.9)];
            outline(c, &o, lw, INK);
            let low = pt(90.0, 0.42);
            for p in [o[1], o[3]] {
                c.line(p.0, p.1, low.0, low.1, lw * 0.5, INK_2);
            }
        }
        12 => {
            outline(c, &ring(10, 1.0), lw, INK);
            outline(c, &ring(5, 0.62), lw * 0.6, INK);
            let (o, i) = (ring(10, 1.0), ring(5, 0.62));
            for k in 0..5 {
                c.line(i[k].0, i[k].1, o[k * 2].0, o[k * 2].1, lw * 0.5, INK_2);
            }
        }
        _ => {
            let (hex, tri) = (ring(6, 1.0), ring(3, 0.62));
            outline(c, &hex, lw, INK);
            outline(c, &tri, lw * 0.6, INK);
            for i in 0..3 {
                for k in [5, 0, 1] {
                    let h = hex[(i * 2 + k) % 6];
                    c.line(tri[i].0, tri[i].1, h.0, h.1, lw * 0.4, INK_2);
                }
            }
        }
    }
    let k = if sides == 12 { 0.44 } else { 0.5 };
    let box_ = Rect::new(
        (mx - rad) as i32,
        (my + drop - rad * 0.4) as i32,
        (rad * 2.0) as u32,
        (rad * 0.8) as u32,
    );
    text_mid(cx, c, &v.to_string(), &sized_px(rad * k, 700), box_);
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
        match &self.roll {
            None => text_mid(cx, c, "Pick what to roll", &BODY.color(INK_3), r),
            Some(Roll::Dice { sides, values }) => {
                // Up to five in a row, two rows.
                let n = values.len().max(1);
                let per_row = if n <= 5 { n } else { n.div_ceil(2) };
                let rows = n.div_ceil(per_row);
                let gap = 20.0;
                let cell = ((r.w as f32 - gap * (per_row as f32 - 1.0)) / per_row as f32)
                    .min((r.h as f32 - 16.0 - gap * (rows as f32 - 1.0)) / rows as f32)
                    .min(240.0);
                let top = my - (rows as f32 * cell + (rows as f32 - 1.0) * gap) / 2.0;
                for (i, v) in values.iter().enumerate() {
                    let (row, col) = (i / per_row, i % per_row);
                    let in_row = if row + 1 == rows {
                        n - row * per_row
                    } else {
                        per_row
                    };
                    let left = mx - (in_row as f32 * cell + (in_row as f32 - 1.0) * gap) / 2.0;
                    let (x, y) = (
                        left + col as f32 * (cell + gap),
                        top + row as f32 * (cell + gap),
                    );
                    if *sides == 6 {
                        pips(c, x, y, cell, *v);
                    } else {
                        shape(
                            cx,
                            c,
                            x + cell / 2.0,
                            y + cell / 2.0,
                            cell / 2.0,
                            *sides,
                            *v,
                        );
                    }
                }
            }
            Some(Roll::Coin(heads)) => {
                let rad = size / 2.0;
                c.stroke_circle(mx, my, rad, 5.0, INK);
                c.stroke_circle(mx, my, rad - 14.0, 2.0, INK_2);
                text_mid(cx, c, if *heads { "Heads" } else { "Tails" }, &DISPLAY, r);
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

// ---------------------------------------------------------------- turned

/// A child turned a quarter: its top is at the screen's left edge, for a device lying on its
/// long side. The child is laid out in a rectangle as wide as this one is tall.
pub struct Turned<M> {
    child: rosie_app::rosie_ui::widget::El<M>,
    r: Rect,
}

pub fn turned<M>(child: rosie_app::rosie_ui::widget::El<M>) -> Turned<M> {
    Turned { child, r: ZERO }
}

impl<M> Turned<M> {
    /// A point of the screen in the child's coordinates.
    fn local(&self, x: i32, y: i32) -> Option<(i32, i32)> {
        self.r
            .contains(x, y)
            .then(|| (self.r.h as i32 - 1 - (y - self.r.y), x - self.r.x))
    }
}

impl<M> Widget<M> for Turned<M> {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, max_h)
    }
    fn layout(&mut self, cx: &mut Ctx, r: Rect) {
        self.r = r;
        self.child.layout(cx, Rect::new(0, 0, r.h, r.w));
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let r = self.r;
        if r.is_empty()
            || r.x < 0
            || r.y < 0
            || r.right() > c.width as i32
            || r.bottom() > c.height as i32
        {
            return;
        }
        let (lw, lh) = (r.h as usize, r.w as usize);
        let mut off = Canvas::new(lw as u32, lh as u32);
        self.child.draw(cx, &mut off);
        let cw = c.width as usize;
        for ly in 0..lh {
            let sx = r.x as usize + ly;
            for lx in 0..lw {
                let sy = r.y as usize + lw - 1 - lx;
                c.pixels[sy * cw + sx] = off.pixels[ly * lw + lx];
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        let (lx, ly) = self.local(x, y)?;
        let (m, l) = self.child.tap(lx, ly)?;
        Some((
            m,
            Rect::new(
                self.r.x + l.y,
                self.r.y + self.r.h as i32 - l.x - l.w as i32,
                l.h,
                l.w,
            ),
        ))
    }
    fn long_press(&self, x: i32, y: i32) -> Option<M> {
        let (lx, ly) = self.local(x, y)?;
        self.child.long_press(lx, ly)
    }
}

// ---------------------------------------------------------------- mana cost

/// A mana cost as its symbols: "{2}{W}{U}" is three.
pub struct ManaCost {
    syms: Vec<String>,
    pics: Symbols,
    d: u32,
    r: Rect,
}

pub fn mana_cost(cost: &str, pics: &Symbols) -> ManaCost {
    ManaCost {
        syms: scryfall::symbols(cost)
            .into_iter()
            .map(String::from)
            .collect(),
        pics: pics.clone(),
        d: 38,
        r: ZERO,
    }
}

impl ManaCost {
    /// Symbols `d` px across.
    pub fn size(mut self, d: u32) -> Self {
        self.d = d;
        self
    }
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
        let y = self.r.y + (self.r.h as i32 - self.d as i32) / 2;
        // Right-aligned in what it was given.
        let total = (self.syms.len() as u32 * (self.d + 6)).saturating_sub(6);
        let x0 = self.r.right() - total.min(self.r.w) as i32;
        for (i, s) in self.syms.iter().enumerate() {
            let x = x0 + (i as u32 * (self.d + 6)) as i32;
            if x + self.d as i32 > self.r.right() {
                break;
            }
            draw_symbol(cx, c, &self.pics, s, x, y, self.d);
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

// ---------------------------------------------------------------- boxed

/// A child on a filled and/or outlined rounded box.
pub struct Boxed<M> {
    child: rosie_app::rosie_ui::widget::El<M>,
    pad: rosie_app::rosie_ui::widget::Insets,
    fill: Option<u8>,
    stroke: Option<(f32, u8)>,
    radius: f32,
    r: Rect,
}

pub fn boxed<M>(
    child: rosie_app::rosie_ui::widget::El<M>,
    pad: rosie_app::rosie_ui::widget::Insets,
) -> Boxed<M> {
    Boxed {
        child,
        pad,
        fill: None,
        stroke: None,
        radius: RADIUS,
        r: ZERO,
    }
}

impl<M> Boxed<M> {
    pub fn fill(mut self, g: u8) -> Self {
        self.fill = Some(g);
        self
    }
    pub fn stroke(mut self, w: f32, g: u8) -> Self {
        self.stroke = Some((w, g));
        self
    }
    pub fn radius(mut self, r: f32) -> Self {
        self.radius = r;
        self
    }
}

impl<M> Widget<M> for Boxed<M> {
    fn measure(&mut self, cx: &mut Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        let (ph, pv) = (self.pad.h().max(0) as u32, self.pad.v().max(0) as u32);
        let (w, h) = self
            .child
            .measure(cx, max_w.saturating_sub(ph), max_h.saturating_sub(pv));
        ((w + ph).min(max_w), h + pv)
    }
    fn layout(&mut self, cx: &mut Ctx, r: Rect) {
        self.r = r;
        self.child.layout(cx, self.pad.shrink(r));
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        if let Some(g) = self.fill {
            c.fill_rounded(self.r, self.radius, g);
        }
        if let Some((w, g)) = self.stroke {
            c.stroke_rounded(self.r, self.radius, w, g);
        }
        self.child.draw(cx, c);
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        self.child.tap(x, y)
    }
    fn long_press(&self, x: i32, y: i32) -> Option<M> {
        self.child.long_press(x, y)
    }
}

// ---------------------------------------------------------------- rules text

enum Piece {
    Text(String),
    Sym(String),
}

/// Rules text with its mana and tap symbols drawn as symbols: "{T}: Add {G}." wraps by word.
pub struct RulesText {
    words: Vec<Vec<Piece>>,
    pics: Symbols,
    style: TextStyle,
    /// (x, y, width, word index, piece index) relative to the widget.
    placed: Vec<(i32, i32, u32, usize, usize)>,
    for_w: u32,
    height: u32,
    r: Rect,
}

pub fn rules_text(text: &str, style: TextStyle, pics: &Symbols) -> RulesText {
    let words = text
        .split_whitespace()
        .map(|w| {
            let mut v = Vec::new();
            let mut rest = w;
            while let Some(a) = rest.find('{') {
                let Some(b) = rest[a..].find('}') else { break };
                if a > 0 {
                    v.push(Piece::Text(rest[..a].to_string()));
                }
                v.push(Piece::Sym(rest[a + 1..a + b].to_string()));
                rest = &rest[a + b + 1..];
            }
            if !rest.is_empty() {
                v.push(Piece::Text(rest.to_string()));
            }
            v
        })
        .collect();
    RulesText {
        words,
        pics: pics.clone(),
        style,
        placed: Vec::new(),
        for_w: u32::MAX,
        height: 0,
        r: ZERO,
    }
}

impl RulesText {
    fn line_h(&self) -> u32 {
        (self.style.px() * self.style.line_height).ceil() as u32
    }
    fn sym_d(&self) -> u32 {
        (self.style.px() * 1.05) as u32
    }
    fn place(&mut self, cx: &mut Ctx, w: u32) {
        if self.for_w == w {
            return;
        }
        let (lh, d, space) = (self.line_h(), self.sym_d(), (self.style.px() * 0.27) as i32);
        let (mut x, mut y) = (0i32, 0i32);
        self.placed.clear();
        for (wi, word) in self.words.iter().enumerate() {
            let widths: Vec<u32> = word
                .iter()
                .map(|p| match p {
                    Piece::Text(s) => cx.text.width(s, &self.style),
                    Piece::Sym(_) => d + 3,
                })
                .collect();
            let total: u32 = widths.iter().sum();
            if x > 0 && x as u32 + total > w {
                x = 0;
                y += lh as i32;
            }
            for (pi, pw) in widths.iter().enumerate() {
                self.placed.push((x, y, *pw, wi, pi));
                x += *pw as i32;
            }
            x += space;
        }
        self.for_w = w;
        self.height = if self.words.is_empty() {
            0
        } else {
            y as u32 + lh
        };
    }
}

impl<M> Widget<M> for RulesText {
    fn measure(&mut self, cx: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        self.place(cx, max_w);
        (max_w, self.height)
    }
    fn layout(&mut self, cx: &mut Ctx, r: Rect) {
        self.place(cx, r.w);
        self.r = r;
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let (lh, d) = (self.line_h(), self.sym_d());
        for &(x, y, w, wi, pi) in &self.placed {
            let (px, py) = (self.r.x + x, self.r.y + y);
            match &self.words[wi][pi] {
                Piece::Text(s) => {
                    cx.text.draw(
                        c,
                        s,
                        &self.style,
                        Rect::new(px, py, w + 8, lh),
                        TextAlign::Left,
                        Some(1),
                    );
                }
                Piece::Sym(s) => draw_symbol(
                    cx,
                    c,
                    &self.pics,
                    s,
                    px + 1,
                    py + (lh as i32 - d as i32) / 2,
                    d,
                ),
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

// ---------------------------------------------------------------- lead

/// Text that wraps over as many lines as it needs, with something at its right end
/// (a mana cost, a power/toughness box).
pub struct Lead<M> {
    text: String,
    style: TextStyle,
    tail: Option<rosie_app::rosie_ui::widget::El<M>>,
    tail_size: (u32, u32),
    text_h: u32,
    r: Rect,
}

pub fn lead<M>(
    text: impl Into<String>,
    style: TextStyle,
    tail: Option<rosie_app::rosie_ui::widget::El<M>>,
) -> Lead<M> {
    Lead {
        text: text.into(),
        style,
        tail,
        tail_size: (0, 0),
        text_h: 0,
        r: ZERO,
    }
}

impl<M> Lead<M> {
    const GAP: u32 = 16;
    fn text_w(&self, w: u32) -> u32 {
        if self.tail_size.0 == 0 {
            w
        } else {
            w.saturating_sub(self.tail_size.0 + Self::GAP)
        }
    }
}

impl<M> Widget<M> for Lead<M> {
    fn measure(&mut self, cx: &mut Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        self.tail_size = self
            .tail
            .as_mut()
            .map_or((0, 0), |t| t.measure(cx, max_w / 2, max_h));
        self.text_h = cx
            .text
            .measure(
                &self.text,
                &self.style,
                Some(self.text_w(max_w).max(1)),
                None,
            )
            .1;
        (max_w, self.text_h.max(self.tail_size.1))
    }
    fn layout(&mut self, cx: &mut Ctx, r: Rect) {
        self.measure(cx, r.w, u32::MAX);
        self.r = r;
        let (tw, th) = self.tail_size;
        if let Some(t) = self.tail.as_mut() {
            t.layout(
                cx,
                Rect::new(
                    r.right() - tw as i32,
                    r.y + (r.h as i32 - th as i32) / 2,
                    tw,
                    th,
                ),
            );
        }
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let r = self.r;
        let area = Rect::new(
            r.x,
            r.y + (r.h as i32 - self.text_h as i32) / 2,
            self.text_w(r.w),
            self.text_h,
        );
        cx.text
            .draw(c, &self.text, &self.style, area, TextAlign::Left, None);
        if let Some(t) = &self.tail {
            t.draw(cx, c);
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        self.tail.as_ref()?.tap(x, y)
    }
}
