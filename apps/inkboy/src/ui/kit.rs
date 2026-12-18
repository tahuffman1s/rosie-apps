//! The parts the screens are made of, drawn in square dots (see `crate::pixel`): text,
//! buttons, rows of a list, boxes, a framed picture.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rosie_app::rosie_ui::canvas::{Canvas, GreyImage};
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx, El, Widget};
use rosie_app::rosie_ui::Rect;

use crate::pixel::{self, ADVANCE, CAP, LEADING};

const ZERO: Rect = Rect::new(0, 0, 0, 0);
/// Thickness of frames and of the shadow under what can be pressed.
pub const T: i32 = 4;
pub const BUTTON: u32 = 68;

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(x, y, w.max(0) as u32, h.max(0) as u32)
}

// ---------------------------------------------------------------- going down

thread_local! {
    /// The raised box last touched (face and shadow), and when.
    static TOUCHED: Cell<Option<(Rect, Instant)>> = const { Cell::new(None) };
}

/// A raised box `r` was touched: the finger going down shows its face lit (the runtime
/// inverts the rect returned, here the face alone), and when it comes up the box goes down
/// onto its shadow before anything else happens ([`take_touched`], [`sink`]).
fn touched(r: Rect) -> Rect {
    TOUCHED.with(|t| t.set(Some((r, Instant::now()))));
    rect(r.x, r.y, r.w as i32 - T, r.h as i32 - T)
}

/// The raised box touched just now, if any: once.
pub fn take_touched() -> Option<Rect> {
    TOUCHED
        .with(|t| t.take())
        .filter(|(_, at)| at.elapsed() < Duration::from_secs(1))
        .map(|(r, _)| r)
}

/// The dots of `r` (within the canvas), row by row.
pub fn region(c: &Canvas, r: Rect) -> Vec<u8> {
    let r = r.intersect(&Rect::new(0, 0, c.width, c.height));
    let w = c.width as usize;
    (r.y..r.bottom())
        .flat_map(|y| {
            let o = y as usize * w + r.x as usize;
            c.pixels[o..o + r.w as usize].iter().copied()
        })
        .collect()
}

/// Put back dots taken with [`region`].
pub fn paste(c: &mut Canvas, r: Rect, dots: &[u8]) {
    let r = r.intersect(&Rect::new(0, 0, c.width, c.height));
    let (w, rw) = (c.width as usize, r.w as usize);
    for (i, y) in (r.y..r.bottom()).enumerate() {
        let o = y as usize * w + r.x as usize;
        c.pixels[o..o + rw].copy_from_slice(&dots[i * rw..(i + 1) * rw]);
    }
}

/// The raised box at `r` drawn gone down: its face moved onto its shadow, paper where it
/// was.
pub fn sink(c: &mut Canvas, r: Rect) {
    let r = r.intersect(&Rect::new(0, 0, c.width, c.height));
    if r.w as i32 <= T || r.h as i32 <= T {
        return;
    }
    let (w, t) = (c.width as usize, T as usize);
    let (x0, fw) = (r.x as usize, r.w as usize - t);
    // From the bottom up, so that what is moved is not overwritten first.
    for y in (r.y as usize..r.bottom() as usize - t).rev() {
        let from = y * w + x0;
        c.pixels.copy_within(from..from + fw, (y + t) * w + x0 + t);
    }
    c.fill_rect(rect(r.x, r.y, r.w as i32, T), PAPER);
    c.fill_rect(rect(r.x, r.y, T, r.h as i32), PAPER);
}

// ---------------------------------------------------------------- text

pub struct PText {
    s: String,
    scale: i32,
    grey: u8,
    centre: bool,
    bold: bool,
    most: usize,
    lines: Vec<String>,
    r: Rect,
}

/// Text in the app's letters, `scale` screen dots to a dot.
pub fn ptext(s: impl Into<String>, scale: i32) -> PText {
    PText {
        s: s.into(),
        scale,
        grey: INK,
        centre: false,
        bold: false,
        most: 20,
        lines: Vec::new(),
        r: ZERO,
    }
}

impl PText {
    pub fn grey(mut self, g: u8) -> Self {
        self.grey = g;
        self
    }
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
    pub fn centre(mut self) -> Self {
        self.centre = true;
        self
    }
    pub fn lines(mut self, most: usize) -> Self {
        self.most = most;
        self
    }
    fn height(&self, lines: usize) -> u32 {
        // The last line keeps room for its tails, not for a gap.
        ((lines as i32 * LEADING - 1).max(0) * self.scale) as u32
    }
}

impl<M> Widget<M> for PText {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        let cols = (max_w as i32 / (pixel::advance(self.bold) * self.scale)).max(1) as usize;
        self.lines = pixel::wrap(&self.s, cols, self.most);
        let w = if self.centre {
            max_w
        } else {
            self.lines
                .iter()
                .map(|l| pixel::width_of(l, self.scale, self.bold))
                .max()
                .unwrap_or(0) as u32
        };
        (w, self.height(self.lines.len()))
    }
    fn layout(&mut self, cx: &mut Ctx, r: Rect) {
        <Self as Widget<M>>::measure(self, cx, r.w, r.h);
        self.r = r;
    }
    fn draw(&self, _: &mut Ctx, c: &mut Canvas) {
        for (i, line) in self.lines.iter().enumerate() {
            let x = if self.centre {
                self.r.x + (self.r.w as i32 - pixel::width_of(line, self.scale, self.bold)) / 2
            } else {
                self.r.x
            };
            let y = self.r.y + i as i32 * LEADING * self.scale;
            pixel::text_of(c, line, x, y, self.scale, self.grey, self.bold);
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

// ---------------------------------------------------------------- button

pub struct PButton<M> {
    label: String,
    on_tap: M,
    primary: bool,
    scale: i32,
    r: Rect,
}

/// A button that stands off the page. The main one of a screen is black.
pub fn pbutton<M>(label: impl Into<String>, on_tap: M) -> PButton<M> {
    PButton {
        label: label.into(),
        on_tap,
        primary: false,
        scale: 2,
        r: ZERO,
    }
}

impl<M> PButton<M> {
    pub fn primary(mut self) -> Self {
        self.primary = true;
        self.scale = 3;
        self
    }
}

impl<M: Clone> Widget<M> for PButton<M> {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, BUTTON)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, _: &mut Ctx, c: &mut Canvas) {
        let (fill, ink) = if self.primary {
            (INK, PAPER)
        } else {
            (PAPER, INK)
        };
        let top = pixel::raised(c, self.r, T, fill);
        if self.primary {
            // A light line inside the edge, as on a key that is lit.
            let g = 2 * T;
            let inner = rect(
                top.x + g,
                top.y + g,
                top.w as i32 - 2 * g,
                top.h as i32 - 2 * g,
            );
            pixel::frame(c, inner, 2, PAPER, INK);
        }
        pixel::mid_of(c, &self.label, top, self.scale, ink, true);
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        self.r
            .contains(x, y)
            .then(|| (self.on_tap.clone(), touched(self.r)))
    }
}

// ---------------------------------------------------------------- picture

pub struct Shot {
    img: Option<Rc<GreyImage>>,
    /// What to write where there is no picture yet.
    empty: &'static str,
    r: Rect,
}

/// A picture of a game in a frame; without one, a checkered screen with a word on it.
pub fn shot(img: Option<Rc<GreyImage>>, empty: &'static str) -> Shot {
    Shot {
        img,
        empty,
        r: ZERO,
    }
}

fn draw_shot(c: &mut Canvas, r: Rect, img: Option<&GreyImage>, empty: &str) {
    let t = if r.w >= 300 { T } else { 2 };
    pixel::frame(c, r, t, INK, PAPER);
    let inner = rect(r.x + t, r.y + t, r.w as i32 - 2 * t, r.h as i32 - 2 * t);
    match img {
        Some(img) => c.draw_image(img, inner),
        None => {
            pixel::checker(c, inner, t * 2, PAPER, FILL);
            if empty == "?" {
                // A game not played yet: a cartridge still in its wrapping.
                let scale = (inner.h as i32 / 16).max(2);
                let (w, h) = pixel::sprite_size(&pixel::CART, scale);
                let (x, y) = (
                    inner.x + (inner.w as i32 - w) / 2,
                    inner.y + (inner.h as i32 - h) / 2,
                );
                pixel::sprite(c, &pixel::CART, x, y, scale);
                return;
            }
            let scale = if r.w >= 150 { 3 } else { 2 };
            let w = pixel::width(empty, scale) + 4 * scale;
            let h = (CAP + 4) * scale;
            let tag = rect(
                inner.x + (inner.w as i32 - w) / 2,
                inner.y + (inner.h as i32 - h) / 2,
                w,
                h,
            );
            c.fill_rect(tag, INK);
            pixel::text_mid(c, empty, tag, scale, PAPER);
        }
    }
}

impl<M> Widget<M> for Shot {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, max_h)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, _: &mut Ctx, c: &mut Canvas) {
        draw_shot(c, self.r, self.img.as_deref(), self.empty);
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

// ---------------------------------------------------------------- row

pub enum Trail {
    None,
    /// A pointer: this leads somewhere.
    Arrow,
    /// ON or OFF.
    Switch(bool),
}

pub struct PRow<M> {
    title: String,
    sub: String,
    /// A word in a black tag after the second line ("NEW").
    tag: Option<&'static str>,
    thumb: Option<(Option<Rc<GreyImage>>, &'static str, u32, u32)>,
    trail: Trail,
    on_tap: Option<M>,
    h: u32,
    r: Rect,
}

/// A row of a list: a name, a line under it, and what a tap does.
pub fn prow<M>(title: impl Into<String>) -> PRow<M> {
    PRow {
        title: title.into(),
        sub: String::new(),
        tag: None,
        thumb: None,
        trail: Trail::None,
        on_tap: None,
        h: 84,
        r: ZERO,
    }
}

impl<M> PRow<M> {
    pub fn sub(mut self, s: impl Into<String>) -> Self {
        self.sub = s.into();
        self
    }
    pub fn tag(mut self, t: &'static str) -> Self {
        self.tag = Some(t);
        self
    }
    /// A picture before the name, `w` by `h`, and the word shown when there is none.
    pub fn thumb(
        mut self,
        img: Option<Rc<GreyImage>>,
        empty: &'static str,
        w: u32,
        h: u32,
    ) -> Self {
        self.thumb = Some((img, empty, w, h));
        self.h = self.h.max(h + 22);
        self
    }
    pub fn trail(mut self, t: Trail) -> Self {
        self.trail = t;
        self
    }
    pub fn on_tap(mut self, m: M) -> Self {
        self.on_tap = Some(m);
        self
    }
}

impl<M: Clone> Widget<M> for PRow<M> {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, self.h)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, _: &mut Ctx, c: &mut Canvas) {
        let r = self.r;
        let (mut x, right) = (r.x + MARGIN, r.x + r.w as i32 - MARGIN);
        let mid = r.y + (r.h as i32 - 3) / 2;
        if let Some((img, empty, w, h)) = &self.thumb {
            let at = rect(x, mid - *h as i32 / 2, *w as i32, *h as i32);
            draw_shot(c, at, img.as_deref(), empty);
            x += *w as i32 + M;
        }
        let mut end = right;
        match self.trail {
            Trail::None => {}
            Trail::Arrow => {
                end -= pixel::width("\u{25b6}", 3);
                pixel::text(c, "\u{25b6}", end, mid - CAP * 3 / 2, 3, INK);
                end -= M;
            }
            Trail::Switch(on) => {
                let (w, h) = (92, 44);
                end -= w;
                let at = rect(end, mid - h / 2, w, h);
                if on {
                    pixel::block(c, at, T, INK);
                    pixel::mid_of(c, "ON", at, 3, PAPER, true);
                } else {
                    pixel::frame(c, at, T, INK, PAPER);
                    pixel::mid_of(c, "OFF", at, 3, INK, true);
                }
                end -= M;
            }
        }
        let cols = ((end - x) / (ADVANCE * 2)).max(4) as usize;
        let title = pixel::wrap(&self.title, cols * 4 / 7, 1);
        let title = title.first().map_or("", |s| s.as_str());
        let sub = pixel::wrap(&self.sub, cols, 2);
        if sub.is_empty() && self.tag.is_none() {
            pixel::text_of(c, title, x, mid - CAP * 3 / 2, 3, INK, true);
        } else {
            // The name, then the smaller lines, together in the middle of the row.
            let below = sub.len().max(1) as i32 * LEADING * 2;
            let top = mid - (CAP * 3 + 12 + below - 6) / 2;
            pixel::text_of(c, title, x, top, 3, INK, true);
            let mut y = top + CAP * 3 + 12;
            let mut tx = x;
            if let Some(tag) = self.tag {
                let w = pixel::width(tag, 2) + 12;
                let at = rect(tx, y - 4, w, CAP * 2 + 8);
                c.fill_rect(at, INK);
                pixel::text_mid(c, tag, at, 2, PAPER);
                tx += w + 12;
            }
            for (i, line) in sub.iter().enumerate() {
                pixel::text(c, line, if i == 0 { tx } else { x }, y, 2, INK_2);
                y += LEADING * 2;
            }
        }
        pixel::dotted(
            c,
            r.x + MARGIN,
            r.y + r.h as i32 - 3,
            r.w as i32 - 2 * MARGIN,
            3,
            INK_3,
        );
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        let m = self.on_tap.as_ref()?;
        self.r.contains(x, y).then(|| (m.clone(), self.r))
    }
}

// ---------------------------------------------------------------- one of several

pub struct PChoice<M> {
    labels: Vec<String>,
    selected: usize,
    on_select: Box<dyn Fn(usize) -> M>,
    r: Rect,
}

/// A row of boxes of which one is chosen: it is black, with a pointer.
pub fn pchoice<M>(
    labels: Vec<String>,
    selected: usize,
    on_select: impl Fn(usize) -> M + 'static,
) -> PChoice<M> {
    PChoice {
        labels,
        selected,
        on_select: Box::new(on_select),
        r: ZERO,
    }
}

impl<M> PChoice<M> {
    fn cell(&self, i: usize) -> Rect {
        let n = self.labels.len().max(1) as i32;
        let gap = M;
        let w = (self.r.w as i32 - gap * (n - 1)) / n;
        rect(
            self.r.x + i as i32 * (w + gap),
            self.r.y,
            w,
            self.r.h as i32,
        )
    }
}

impl<M> Widget<M> for PChoice<M> {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, 60)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, _: &mut Ctx, c: &mut Canvas) {
        for (i, label) in self.labels.iter().enumerate() {
            let at = self.cell(i);
            if i == self.selected {
                pixel::block(c, at, T, INK);
                pixel::mid_of(c, &format!("\u{25b6} {label}"), at, 2, PAPER, true);
            } else {
                pixel::frame(c, at, T, INK, PAPER);
                pixel::mid_of(c, label, at, 2, INK, true);
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        (0..self.labels.len())
            .find(|i| self.cell(*i).contains(x, y))
            .map(|i| ((self.on_select)(i), self.cell(i)))
    }
}

// ---------------------------------------------------------------- pages

pub struct PPager<M> {
    page: usize,
    pages: usize,
    prev: M,
    next: M,
    r: Rect,
}

/// "PAGE 1/2" between two pointers.
pub fn ppager<M>(page: usize, pages: usize, prev: M, next: M) -> PPager<M> {
    PPager {
        page,
        pages,
        prev,
        next,
        r: ZERO,
    }
}

impl<M> PPager<M> {
    fn side(&self, right: bool) -> Rect {
        let w = 120;
        let x = if right {
            self.r.x + self.r.w as i32 - w
        } else {
            self.r.x
        };
        rect(x, self.r.y, w, self.r.h as i32)
    }
}

impl<M: Clone> Widget<M> for PPager<M> {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, 56)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, _: &mut Ctx, c: &mut Canvas) {
        let text = format!("PAGE {}/{}", self.page + 1, self.pages);
        pixel::mid_of(c, &text, self.r, 2, INK, true);
        for (right, s, live) in [
            (false, "\u{25c0}", self.page > 0),
            (true, "\u{25b6}", self.page + 1 < self.pages),
        ] {
            pixel::text_mid(c, s, self.side(right), 4, if live { INK } else { LINE });
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        if self.page > 0 && self.side(false).contains(x, y) {
            return Some((self.prev.clone(), self.side(false)));
        }
        if self.page + 1 < self.pages && self.side(true).contains(x, y) {
            return Some((self.next.clone(), self.side(true)));
        }
        None
    }
}

// ---------------------------------------------------------------- boxes

pub struct Panel<M> {
    child: El<M>,
    pad: i32,
    r: Rect,
}

/// The box of a talking screen around something.
pub fn panel<M>(child: El<M>) -> Panel<M> {
    Panel {
        child,
        pad: 2 * T + T / 2 + M,
        r: ZERO,
    }
}

impl<M> Widget<M> for Panel<M> {
    fn measure(&mut self, cx: &mut Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        let p = 2 * self.pad as u32;
        let (_, h) = self
            .child
            .measure(cx, max_w.saturating_sub(p), max_h.saturating_sub(p));
        (max_w, h + p)
    }
    fn layout(&mut self, cx: &mut Ctx, r: Rect) {
        self.r = r;
        let p = self.pad;
        self.child.layout(
            cx,
            rect(r.x + p, r.y + p, r.w as i32 - 2 * p, r.h as i32 - 2 * p),
        );
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        pixel::dialog(c, self.r, T);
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

// ---------------------------------------------------------------- small pictures

pub struct Sprite {
    rows: &'static [&'static str],
    scale: i32,
    r: Rect,
}

pub fn sprite(rows: &'static [&'static str], scale: i32) -> Sprite {
    Sprite {
        rows,
        scale,
        r: ZERO,
    }
}

impl<M> Widget<M> for Sprite {
    fn measure(&mut self, _: &mut Ctx, _: u32, _: u32) -> (u32, u32) {
        let (w, h) = pixel::sprite_size(self.rows, self.scale);
        (w as u32, h as u32)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, _: &mut Ctx, c: &mut Canvas) {
        let (w, h) = pixel::sprite_size(self.rows, self.scale);
        let x = self.r.x + (self.r.w as i32 - w) / 2;
        let y = self.r.y + (self.r.h as i32 - h) / 2;
        pixel::sprite(c, self.rows, x, y, self.scale);
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

// ---------------------------------------------------------------- the top of a screen

pub struct Banner<M> {
    title: String,
    /// Small text at the right end ("4 GAMES").
    side: String,
    close: M,
    r: Rect,
}

/// The top of every screen: the way out, the screen's name in big letters, and a
/// checkered band under them.
pub fn banner<M>(title: impl Into<String>, side: impl Into<String>, close: M) -> Banner<M> {
    Banner {
        title: title.into(),
        side: side.into(),
        close,
        r: ZERO,
    }
}

pub const BANNER: u32 = 84;

impl<M> Banner<M> {
    fn close_at(&self) -> Rect {
        rect(self.r.x + MARGIN - 4, self.r.y + 6, 56, 56)
    }
}

impl<M: Clone> Widget<M> for Banner<M> {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, BANNER)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, _: &mut Ctx, c: &mut Canvas) {
        let r = self.r;
        let at = self.close_at();
        let top = pixel::raised(c, at, T, PAPER);
        let (w, h) = pixel::sprite_size(&pixel::CROSS, 4);
        pixel::sprite(
            c,
            &pixel::CROSS,
            top.x + (top.w as i32 - w) / 2,
            top.y + (top.h as i32 - h) / 2,
            4,
        );
        let x = at.x + at.w as i32 + M;
        let right = r.x + r.w as i32 - MARGIN;
        let side_w = pixel::width(&self.side, 2);
        let cols = ((right - x - side_w - M) / (7 * 4)).max(3) as usize;
        let title = pixel::wrap(&self.title, cols, 1);
        let title = title.first().map_or("", |s| s.as_str());
        // The name with its shadow.
        let ty = at.y + (at.h as i32 - T - CAP * 4) / 2;
        pixel::text_of(c, title, x + 4, ty + 4, 4, LINE, true);
        pixel::text_of(c, title, x, ty, 4, INK, true);
        pixel::text(
            c,
            &self.side,
            right - side_w,
            ty + CAP * 4 - CAP * 2,
            2,
            INK_2,
        );
        pixel::checker(
            c,
            rect(
                r.x + MARGIN,
                r.y + r.h as i32 - 14,
                r.w as i32 - 2 * MARGIN,
                8,
            ),
            4,
            PAPER,
            INK,
        );
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        // A generous target around the small box.
        let at = self.close_at();
        let big = rect(at.x - 16, self.r.y, at.w as i32 + 32, self.r.h as i32);
        big.contains(x, y).then(|| (self.close.clone(), touched(at)))
    }
}

#[cfg(test)]
mod sink_tests {
    use super::*;

    #[test]
    fn a_box_goes_down_onto_its_shadow() {
        let mut c = Canvas::new(60, 40);
        c.fill(PAPER);
        let r = Rect::new(10, 10, 30, 20);
        let face = pixel::raised(&mut c, r, T, PAPER);
        let mut up = Canvas::new(60, 40);
        up.pixels.copy_from_slice(&c.pixels);
        sink(&mut c, r);
        // The face's edges are where the shadow's were; the top left is paper.
        let at = |x: i32, y: i32| c.pixels[y as usize * 60 + x as usize];
        let mid = face.x + face.w as i32 / 2;
        assert_eq!((at(mid, face.y), at(mid, face.y + T)), (PAPER, INK), "the top edge moved down");
        assert_eq!(at(mid, face.bottom() + T - 1), INK, "the bottom edge is the shadow's");
        assert_eq!(at(10, 10), PAPER);
        // Outside the box nothing changed.
        up.fill_rect(r, 0);
        c.fill_rect(r, 0);
        assert_eq!(up.pixels, c.pixels);
        // Touched: the face lights alone, and the box is there to go down, once.
        // What was there comes back.
        let before = region(&up, r);
        paste(&mut c, r, &before);
        assert_eq!(region(&c, r), before);
        assert_eq!(touched(r), face);
        assert_eq!(take_touched(), Some(r));
        assert_eq!(take_touched(), None);
    }
}
