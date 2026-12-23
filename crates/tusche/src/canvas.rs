//! A screen to draw on that knows what changed.
//!
//! A [`Canvas`] is the screen's dots (one byte each, 0 black to 255 white) with shapes to
//! draw on them. Every shape is clipped, and every one notes its **damage**: the tiles in
//! which a dot really changed. Drawing the same thing again damages nothing, so a program
//! can draw its whole picture at every look and still send only what moved:
//!
//! ```
//! use tusche::{Canvas, Ink, Rect};
//! let mut c = Canvas::new(800, 600);
//! c.set_tiles(Rect::new(0, 0, 800, 600), 40);
//! c.fill(Ink::White);
//! let mut tiles = Vec::new();
//! c.take_damage(&mut tiles);
//! c.disc(100, 100, 30, Ink::Black);
//! c.take_damage(&mut tiles);
//! assert_eq!(tiles, vec![21, 22, 23, 41, 42, 43, 61, 62, 63]);
//! ```
//!
//! What a shape is drawn with is an [`Ink`]. Edges are never smoothed: a dot is in a
//! shape or it is not, because a half-grey dot cannot be shown in black and white.

#[allow(unused_imports)]
use crate::prelude::*;

use crate::font::Font;
use crate::panel::{Frame, Rect};
use crate::pattern::Pattern;
use crate::tiles::Grid;

/// What a shape is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Black,
    White,
    /// A grey as black and white dots, by the canvas's pattern: it can go to the panel in
    /// its quickest mode.
    Dots(u8),
    /// A grey as it is: for what is shown in the panel's own greys.
    Grey(u8),
}

/// How text is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// Panel dots to a dot of the letters.
    pub scale: i32,
    /// Every dot doubled sideways (or the font's thick shapes).
    pub bold: bool,
    /// Dots more from one letter to the next.
    pub spacing: i32,
}

impl Style {
    pub const fn new(scale: i32) -> Style {
        Style {
            scale,
            bold: false,
            spacing: 0,
        }
    }

    pub const fn bold(scale: i32) -> Style {
        Style {
            scale,
            bold: true,
            spacing: 0,
        }
    }

    pub const fn spaced(self, spacing: i32) -> Style {
        Style { spacing, ..self }
    }
}

pub struct Canvas {
    w: usize,
    h: usize,
    pixels: Vec<u8>,
    clip: Rect,
    /// The pattern greys of dots are drawn by: the ordered one unless another is set
    /// (made when first needed).
    pattern: Option<Pattern>,
    /// How many greys the dots of [`Ink::Dots`] are of (two: black and white).
    levels: u8,
    anchor: (usize, usize),
    /// The tiles damage is counted in: where they are, a tile's side, how many.
    area: Rect,
    tile: i32,
    grid: Grid,
    damaged: Vec<bool>,
    /// Around what changed outside the tiles.
    stray: Option<Rect>,
}

impl Canvas {
    /// A black canvas without tiles: all damage is one rectangle
    /// (see [`take_damage`](Self::take_damage)).
    pub fn new(w: usize, h: usize) -> Canvas {
        Canvas {
            pixels: vec![0; w * h],
            ..Canvas::empty(w, h)
        }
    }

    /// A canvas of that size that has no dots yet.
    fn empty(w: usize, h: usize) -> Canvas {
        Canvas {
            w,
            h,
            pixels: Vec::new(),
            clip: Rect::new(0, 0, w as u32, h as u32),
            pattern: None,
            levels: 2,
            anchor: (0, 0),
            area: Rect::default(),
            tile: 1,
            grid: Grid::new(0, 0),
            damaged: Vec::new(),
            stray: None,
        }
    }

    pub fn width(&self) -> usize {
        self.w
    }

    pub fn height(&self) -> usize {
        self.h
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.w as u32, self.h as u32)
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// The dots themselves. What is written here is not noted as damage: say so with
    /// [`mark`](Self::mark).
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    /// The whole screen, for a [`Panel`](crate::Panel).
    pub fn frame(&self) -> Frame<'_> {
        Frame {
            pixels: &self.pixels,
            width: self.w,
            height: self.h,
        }
    }

    /// Count damage in tiles of `tile` by `tile` dots over `area` (cut to whole tiles and
    /// to the canvas). Damage noted so far is forgotten.
    pub fn set_tiles(&mut self, area: Rect, tile: u32) {
        let area = area.intersect(&self.bounds());
        let tile = tile.max(1);
        self.grid = Grid::new((area.w / tile) as usize, (area.h / tile) as usize);
        self.area = Rect::new(
            area.x,
            area.y,
            self.grid.cols as u32 * tile,
            self.grid.rows as u32 * tile,
        );
        self.tile = tile as i32;
        self.damaged = vec![false; self.grid.len()];
        self.stray = None;
    }

    /// The tiles damage is counted in.
    pub fn grid(&self) -> Grid {
        self.grid
    }

    /// Where tile `i` is on the screen.
    pub fn tile_rect(&self, i: usize) -> Rect {
        let (col, row) = ((i % self.grid.cols) as i32, (i / self.grid.cols) as i32);
        Rect::new(
            self.area.x + col * self.tile,
            self.area.y + row * self.tile,
            self.tile as u32,
            self.tile as u32,
        )
    }

    /// The pattern [`Ink::Dots`] is drawn by, lying over the screen from `anchor` on.
    pub fn set_pattern(&mut self, pattern: Pattern, anchor: (usize, usize)) {
        self.anchor = (anchor.0 % pattern.width(), anchor.1 % pattern.height());
        self.pattern = Some(pattern);
    }

    /// How many greys [`Ink::Dots`] is drawn in, evenly from black to white: two (black
    /// and white) unless set; four for a panel's quick mode of four greys.
    pub fn set_levels(&mut self, levels: u8) {
        self.levels = levels.max(2);
    }

    /// A canvas over dots that exist already (`w` across), without tiles: to draw with
    /// on another's screen. [`into_pixels`](Self::into_pixels) gives them back.
    pub fn with_pixels(pixels: Vec<u8>, w: usize) -> Canvas {
        let h = pixels.len() / w.max(1);
        Canvas {
            pixels,
            ..Canvas::empty(w, h)
        }
    }

    /// The dots, the canvas given up.
    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }

    /// Nothing is drawn outside `clip` until it is set again.
    pub fn set_clip(&mut self, clip: Rect) {
        self.clip = clip.intersect(&self.bounds());
    }

    pub fn clip(&self) -> Rect {
        self.clip
    }

    /// The tiles in which a dot changed since this was last asked, in `tiles`; and a
    /// rectangle around what changed outside the tiles, if anything did.
    pub fn take_damage(&mut self, tiles: &mut Vec<usize>) -> Option<Rect> {
        tiles.clear();
        for (i, d) in self.damaged.iter_mut().enumerate() {
            if core::mem::take(d) {
                tiles.push(i);
            }
        }
        self.stray.take()
    }

    /// Whether anything changed since damage was last taken.
    pub fn is_damaged(&self) -> bool {
        self.stray.is_some() || self.damaged.contains(&true)
    }

    /// Note `r` as damaged, whatever is in it.
    pub fn mark(&mut self, r: Rect) {
        let r = r.intersect(&self.bounds());
        for y in r.y..r.bottom() {
            self.note(y, r.x, r.right());
        }
    }

    /// Dots `x0 .. x1` of row `y` changed.
    fn note(&mut self, y: i32, x0: i32, x1: i32) {
        let a = self.area;
        let mut stray = |x0: i32, x1: i32| {
            if x0 < x1 {
                let r = Rect::new(x0, y, (x1 - x0) as u32, 1);
                self.stray = Some(self.stray.map_or(r, |s| s.union(&r)));
            }
        };
        if a.is_empty() || y < a.y || y >= a.bottom() {
            return stray(x0, x1);
        }
        stray(x0, x1.min(a.x));
        stray(x0.max(a.right()), x1);
        let (x0, x1) = (x0.max(a.x), x1.min(a.right()));
        if x0 < x1 {
            let row = ((y - a.y) / self.tile) as usize * self.grid.cols;
            for col in (x0 - a.x) / self.tile..=(x1 - 1 - a.x) / self.tile {
                self.damaged[row + col as usize] = true;
            }
        }
    }

    /// The pieces of `x0 .. x1` of row `y` that lie in one tile (or outside them) each.
    fn pieces(&self, y: i32, x0: i32, x1: i32) -> impl Iterator<Item = (i32, i32)> {
        let a = self.area;
        let tiled = !a.is_empty() && y >= a.y && y < a.bottom();
        let (ax, right, t) = (a.x, a.right(), self.tile);
        let mut at = x0;
        core::iter::from_fn(move || {
            if at >= x1 {
                return None;
            }
            let end = if !tiled || at >= right {
                x1
            } else if at < ax {
                ax.min(x1)
            } else {
                (ax + ((at - ax) / t + 1) * t).min(x1)
            };
            let piece = (at, end);
            at = end;
            Some(piece)
        })
    }

    /// Dots `x0 .. x1` of row `y` in `ink`: the one way anything is drawn.
    pub fn span(&mut self, y: i32, x0: i32, x1: i32, ink: Ink) {
        let c = self.clip;
        let (x0, x1) = (x0.max(c.x), x1.min(c.right()));
        if y < c.y || y >= c.bottom() || x0 >= x1 {
            return;
        }
        let o = y as usize * self.w;
        for (a, b) in self.pieces(y, x0, x1) {
            let row = &mut self.pixels[o + a as usize..o + b as usize];
            let changed = match ink {
                Ink::Black | Ink::White | Ink::Grey(_) => {
                    let v = match ink {
                        Ink::Black => 0,
                        Ink::White => 255,
                        Ink::Grey(g) | Ink::Dots(g) => g,
                    };
                    let changed = row.iter().any(|p| *p != v);
                    if changed {
                        row.fill(v);
                    }
                    changed
                }
                Ink::Dots(g) => {
                    let pattern = self.pattern.get_or_insert_with(Pattern::bayer4);
                    let (pw, ph) = (pattern.width(), pattern.height());
                    let py = y as usize + ph - self.anchor.1;
                    let steps = pattern.row(py);
                    let mut k = (a as usize + pw - self.anchor.0) % pw;
                    let mut changed = false;
                    for p in row {
                        let v = match self.levels {
                            2 => (g as u16 >= steps[k]) as u8 * 255,
                            n => pattern.level(g, k, py, n),
                        };
                        changed |= *p != v;
                        *p = v;
                        k = if k + 1 == pw { 0 } else { k + 1 };
                    }
                    changed
                }
            };
            if changed {
                self.note(y, a, b);
            }
        }
    }

    /// The whole canvas (what the clip leaves of it).
    pub fn fill(&mut self, ink: Ink) {
        self.rect(self.bounds(), ink);
    }

    pub fn rect(&mut self, r: Rect, ink: Ink) {
        let r = r.intersect(&self.clip);
        for y in r.y..r.bottom() {
            self.span(y, r.x, r.right(), ink);
        }
    }

    pub fn dot(&mut self, x: i32, y: i32, ink: Ink) {
        self.span(y, x, x + 1, ink);
    }

    /// A line `t` dots thick around the inside of `r`.
    pub fn outline(&mut self, r: Rect, t: u32, ink: Ink) {
        let t = t.min(r.w / 2 + 1).min(r.h / 2 + 1);
        let ti = t as i32;
        self.rect(Rect::new(r.x, r.y, r.w, t), ink);
        self.rect(Rect::new(r.x, r.bottom() - ti, r.w, t), ink);
        self.rect(Rect::new(r.x, r.y, t, r.h), ink);
        self.rect(Rect::new(r.right() - ti, r.y, t, r.h), ink);
    }

    /// A filled box whose corners are cut by one step of `step` dots.
    pub fn block(&mut self, r: Rect, step: i32, ink: Ink) {
        let (w, h) = (r.w as i32, r.h as i32);
        self.rect(
            Rect::new(r.x + step, r.y, (w - 2 * step).max(0) as u32, r.h),
            ink,
        );
        self.rect(
            Rect::new(r.x, r.y + step, r.w, (h - 2 * step).max(0) as u32),
            ink,
        );
    }

    /// A box with a border `step` dots thick and stepped corners, filled inside.
    pub fn stepped(&mut self, r: Rect, step: i32, border: Ink, fill: Ink) {
        self.block(r, step, border);
        let inner = Rect::new(
            r.x + step,
            r.y + step,
            (r.w as i32 - 2 * step).max(0) as u32,
            (r.h as i32 - 2 * step).max(0) as u32,
        );
        self.block(inner, step, fill);
    }

    /// A line from one dot to another, `t` dots thick.
    pub fn line(&mut self, from: (i32, i32), to: (i32, i32), t: u32, ink: Ink) {
        let ((mut x, mut y), (x1, y1)) = (from, to);
        let (dx, dy) = ((x1 - x).abs(), -(y1 - y).abs());
        let (sx, sy) = (if x < x1 { 1 } else { -1 }, if y < y1 { 1 } else { -1 });
        let mut err = dx + dy;
        let (t, half) = (t.max(1), (t.max(1) / 2) as i32);
        loop {
            if t == 1 {
                self.dot(x, y, ink);
            } else {
                self.rect(Rect::new(x - half, y - half, t, t), ink);
            }
            if (x, y) == (x1, y1) {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    /// A filled circle: the dots within `r` of (cx, cy).
    pub fn disc(&mut self, cx: i32, cy: i32, r: i32, ink: Ink) {
        self.ring(cx, cy, r, r + 1, ink);
    }

    /// A circle's line, `t` dots thick, inwards from `r`.
    pub fn ring(&mut self, cx: i32, cy: i32, r: i32, t: i32, ink: Ink) {
        if r < 0 {
            return;
        }
        let inner = r - t;
        for dy in -r..=r {
            let out = isqrt(r * r - dy * dy);
            if inner < 0 || dy.abs() > inner {
                self.span(cy + dy, cx - out, cx + out + 1, ink);
            } else {
                let hole = isqrt(inner * inner - dy * dy);
                self.span(cy + dy, cx - out, cx - hole, ink);
                self.span(cy + dy, cx + hole + 1, cx + out + 1, ink);
            }
        }
    }

    /// A filled triangle, its corners and edges included.
    pub fn triangle(&mut self, a: (i32, i32), b: (i32, i32), c: (i32, i32), ink: Ink) {
        let (top, bottom) = (
            a.1.min(b.1).min(c.1).max(self.clip.y),
            a.1.max(b.1).max(c.1).min(self.clip.bottom() - 1),
        );
        for y in top..=bottom {
            let (mut lo, mut hi) = (i32::MAX, i32::MIN);
            for (p, q) in [(a, b), (b, c), (c, a)] {
                let (p, q) = if p.1 <= q.1 { (p, q) } else { (q, p) };
                if y < p.1 || y > q.1 {
                    continue;
                }
                if p.1 == q.1 {
                    lo = lo.min(p.0.min(q.0));
                    hi = hi.max(p.0.max(q.0));
                } else {
                    // Where the edge is in this row, to the nearest dot.
                    let n = (y - p.1) as i64 * (q.0 - p.0) as i64;
                    let d = (q.1 - p.1) as i64;
                    let x = p.0 + ((2 * n + d).div_euclid(2 * d)) as i32;
                    lo = lo.min(x);
                    hi = hi.max(x);
                }
            }
            if lo <= hi {
                self.span(y, lo, hi + 1, ink);
            }
        }
    }

    /// A filled shape with any number of corners: a dot is inside when a line from it
    /// crosses the outline an odd number of times.
    pub fn polygon(&mut self, points: &[(i32, i32)], ink: Ink) {
        if points.len() < 3 {
            return;
        }
        let top = points
            .iter()
            .map(|p| p.1)
            .min()
            .unwrap_or(0)
            .max(self.clip.y);
        let bottom = points
            .iter()
            .map(|p| p.1)
            .max()
            .unwrap_or(0)
            .min(self.clip.bottom());
        let mut xs: Vec<i32> = Vec::new();
        for y in top..bottom {
            xs.clear();
            for (k, p) in points.iter().enumerate() {
                let q = points[(k + 1) % points.len()];
                let (p, q) = if p.1 <= q.1 { (*p, q) } else { (q, *p) };
                // The row is crossed through its middle: an edge has its top, not its bottom.
                if y < p.1 || y >= q.1 {
                    continue;
                }
                let n = (2 * (y - p.1) + 1) as i64 * (q.0 - p.0) as i64;
                let d = 2 * (q.1 - p.1) as i64;
                xs.push(p.0 + ((2 * n + d).div_euclid(2 * d)) as i32);
            }
            xs.sort_unstable();
            for pair in xs.chunks_exact(2) {
                self.span(y, pair[0], pair[1], ink);
            }
        }
    }

    /// A small picture of greys, `w` dots across, each `scale` panel dots square, its top
    /// left at (x, y). Dots of the grey `key` are left out.
    pub fn sprite(&mut self, dots: &[u8], w: usize, key: Option<u8>, x: i32, y: i32, scale: i32) {
        for (j, row) in dots.chunks_exact(w.max(1)).enumerate() {
            let mut i = 0;
            while i < row.len() {
                let v = row[i];
                let start = i;
                while i < row.len() && row[i] == v {
                    i += 1;
                }
                if Some(v) != key {
                    let r = Rect::new(
                        x + start as i32 * scale,
                        y + j as i32 * scale,
                        ((i - start) as i32 * scale) as u32,
                        scale as u32,
                    );
                    self.rect(r, Ink::Grey(v));
                }
            }
        }
    }

    /// The greys in `r` turned into black and white dots, by the canvas's pattern.
    pub fn dither(&mut self, r: Rect) {
        let r = r.intersect(&self.clip);
        // The pattern is taken out while the dots are written, and put back.
        let pattern = self.pattern.take().unwrap_or_else(Pattern::bayer4);
        let (pw, ph, levels) = (pattern.width(), pattern.height(), self.levels);
        for y in r.y..r.bottom() {
            let o = y as usize * self.w;
            for (a, b) in self.pieces(y, r.x, r.right()) {
                let py = y as usize + ph - self.anchor.1;
                let steps = pattern.row(py);
                let mut changed = false;
                for x in a as usize..b as usize {
                    let p = &mut self.pixels[o + x];
                    let k = (x + pw - self.anchor.0) % pw;
                    let v = match levels {
                        2 => (*p as u16 >= steps[k]) as u8 * 255,
                        n => pattern.level(*p, k, py, n),
                    };
                    changed |= *p != v;
                    *p = v;
                }
                if changed {
                    self.note(y, a, b);
                }
            }
        }
        self.pattern = Some(pattern);
    }

    /// One line of text with its top left corner at (x, y).
    pub fn text(&mut self, font: &Font, s: &str, x: i32, y: i32, style: Style, ink: Ink) {
        let (scale, cell) = (style.scale, font.width as i32 + 1);
        let mut gx = x;
        for ch in s.chars() {
            let wide = font
                .thick
                .filter(|_| style.bold)
                .and_then(|thick| thick(ch));
            for (row, bits) in font.glyph(ch).iter().enumerate() {
                let bits = match wide {
                    Some(wide) => wide[row] as u16,
                    None if style.bold => (*bits as u16) << 1 | *bits as u16,
                    None => (*bits as u16) << 1,
                };
                // Runs of dots as one rectangle each.
                let mut col = 0;
                while col < cell {
                    if bits & (1 << (cell - 1 - col)) == 0 {
                        col += 1;
                        continue;
                    }
                    let start = col;
                    while col < cell && bits & (1 << (cell - 1 - col)) != 0 {
                        col += 1;
                    }
                    self.rect(
                        Rect::new(
                            gx + start * scale,
                            y + row as i32 * scale,
                            ((col - start) * scale) as u32,
                            scale as u32,
                        ),
                        ink,
                    );
                }
            }
            gx += (font.advance + style.spacing) * scale;
        }
    }

    /// A line of text in the middle of `r` (capitals centred; tails hang below).
    pub fn text_mid(&mut self, font: &Font, s: &str, r: Rect, style: Style, ink: Ink) {
        let x = r.x + (r.w as i32 - crate::text::width(font, s, style)) / 2;
        let y = r.y + (r.h as i32 - font.cap * style.scale) / 2;
        self.text(font, s, x, y, style, ink);
    }
}

/// The whole root of a number that is not negative.
fn isqrt(n: i32) -> i32 {
    let n = n.max(0) as u64;
    // A guess from the number's size, made better until it stands.
    let mut r = 1u64 << (64 - n.leading_zeros()).div_ceil(2);
    loop {
        let next = (r + n / r.max(1)) / 2;
        if next >= r {
            break;
        }
        r = next;
    }
    while r * r > n {
        r -= 1;
    }
    r as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas() -> (Canvas, Vec<usize>) {
        let mut c = Canvas::new(200, 120);
        c.set_tiles(Rect::new(20, 10, 160, 100), 20);
        c.fill(Ink::White);
        let mut tiles = Vec::new();
        c.take_damage(&mut tiles);
        (c, tiles)
    }

    fn blacks(c: &Canvas) -> usize {
        c.pixels().iter().filter(|p| **p == 0).count()
    }

    #[test]
    fn only_tiles_in_which_a_dot_changed_are_damaged() {
        let (mut c, mut tiles) = canvas();
        assert_eq!(c.grid(), Grid::new(8, 5));
        c.rect(Rect::new(35, 25, 30, 10), Ink::Black);
        assert_eq!(c.take_damage(&mut tiles), None);
        assert_eq!(tiles, vec![0, 1, 2, 8, 9, 10]);
        assert_eq!(c.tile_rect(9), Rect::new(40, 30, 20, 20));
        // The same again: nothing.
        c.rect(Rect::new(35, 25, 30, 10), Ink::Black);
        assert!(!c.is_damaged());
        // Half of it white again: only the tiles that half is in.
        c.rect(Rect::new(35, 30, 30, 5), Ink::White);
        c.take_damage(&mut tiles);
        assert_eq!(tiles, vec![8, 9, 10]);
        // Outside the tiles: a rectangle around it.
        c.rect(Rect::new(0, 0, 30, 4), Ink::Black);
        c.rect(Rect::new(190, 50, 5, 5), Ink::Black);
        assert_eq!(c.take_damage(&mut tiles), Some(Rect::new(0, 0, 195, 55)));
        assert!(tiles.is_empty());
        // Across the edge of the tiles: both.
        c.rect(Rect::new(10, 100, 20, 5), Ink::Black);
        assert_eq!(c.take_damage(&mut tiles), Some(Rect::new(10, 100, 10, 5)));
        assert_eq!(tiles, vec![32]);
    }

    #[test]
    fn a_grey_of_dots_is_black_and_white_and_fixed_to_the_screen() {
        let (mut c, mut tiles) = canvas();
        c.rect(Rect::new(20, 10, 40, 40), Ink::Dots(128));
        assert!(c.pixels().iter().all(|p| *p == 0 || *p == 255));
        assert_eq!(blacks(&c), 800);
        c.take_damage(&mut tiles);
        // A part of it again, from another corner: the same dots, no damage.
        c.rect(Rect::new(33, 17, 20, 20), Ink::Dots(128));
        assert!(!c.is_damaged());
        // Greys as they are, then turned into the same dots.
        c.rect(Rect::new(20, 10, 40, 40), Ink::Grey(128));
        c.dither(Rect::new(20, 10, 40, 40));
        assert_eq!(blacks(&c), 800);
    }

    #[test]
    fn four_greys_and_a_canvas_over_dots_that_exist() {
        let (mut c, _) = canvas();
        c.set_levels(4);
        c.rect(Rect::new(20, 10, 40, 40), Ink::Dots(128));
        let mut seen: Vec<u8> = c.pixels().to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(
            seen,
            vec![85, 170, 255],
            "the two greys about the middle, and the paper"
        );
        c.rect(Rect::new(20, 10, 40, 40), Ink::Grey(40));
        c.dither(Rect::new(20, 10, 40, 40));
        assert!(
            c.pixels().iter().all(|p| p % 85 == 0)
                && c.pixels().contains(&0)
                && c.pixels().contains(&85)
        );
        // Another's dots drawn on and given back.
        let mut c = Canvas::with_pixels(vec![255; 30 * 20], 30);
        assert_eq!((c.width(), c.height()), (30, 20));
        c.rect(Rect::new(28, 18, 10, 10), Ink::Black);
        assert_eq!(
            c.take_damage(&mut Vec::new()),
            Some(Rect::new(28, 18, 2, 2))
        );
        let back = c.into_pixels();
        assert_eq!(back.iter().filter(|p| **p == 0).count(), 4);
    }

    #[test]
    fn nothing_is_drawn_outside_the_clip_or_the_canvas() {
        let (mut c, _) = canvas();
        c.set_clip(Rect::new(50, 50, 20, 20));
        c.fill(Ink::Black);
        c.disc(60, 60, 500, Ink::Black);
        c.line((-50, -50), (400, 300), 3, Ink::Black);
        c.triangle((-10, -10), (300, 0), (0, 300), Ink::Black);
        assert_eq!(blacks(&c), 400);
        c.set_clip(c.bounds());
        c.text(&Font::ink(), "OUT", 190, 115, Style::bold(4), Ink::Black);
        c.polygon(&[(-5, -5), (500, 60), (-5, 200)], Ink::Black);
    }

    #[test]
    fn shapes_are_the_dots_they_should_be() {
        let (mut c, _) = canvas();
        c.disc(100, 60, 10, Ink::Black);
        // The dots within ten of the middle.
        let want = (-10i32..=10)
            .flat_map(|y| (-10i32..=10).map(move |x| (x, y)))
            .filter(|(x, y)| x * x + y * y <= 100)
            .count();
        assert_eq!(blacks(&c), want);
        c.ring(100, 60, 10, 3, Ink::White);
        let hole = (-10i32..=10)
            .flat_map(|y| (-10i32..=10).map(move |x| (x, y)))
            .filter(|(x, y)| x * x + y * y <= 49)
            .count();
        assert_eq!(blacks(&c), hole);

        let (mut c, _) = canvas();
        c.outline(Rect::new(10, 10, 20, 10), 2, Ink::Black);
        assert_eq!(blacks(&c), 200 - 16 * 6);
        c.fill(Ink::White);
        c.stepped(Rect::new(10, 10, 20, 10), 2, Ink::Black, Ink::White);
        // The border, less its four corners, less the inside (which has its corners cut too).
        assert_eq!(blacks(&c), (200 - 16) - (16 * 6 - 16));
        c.fill(Ink::White);
        c.line((5, 5), (25, 15), 1, Ink::Black);
        assert_eq!(blacks(&c), 21);
        assert_eq!((c.pixels()[5 * 200 + 5], c.pixels()[15 * 200 + 25]), (0, 0));
    }

    #[test]
    fn a_square_is_the_same_as_two_triangles_or_a_polygon() {
        let (mut a, _) = canvas();
        a.rect(Rect::new(30, 20, 50, 40), Ink::Black);
        let (mut b, _) = canvas();
        b.triangle((30, 20), (79, 20), (30, 59), Ink::Black);
        b.triangle((79, 20), (79, 59), (30, 59), Ink::Black);
        assert!(a.pixels() == b.pixels());
        let (mut p, _) = canvas();
        p.polygon(&[(30, 20), (80, 20), (80, 60), (30, 60)], Ink::Black);
        assert!(a.pixels() == p.pixels());
        // A shape with a dent: no dot of the dent.
        let (mut p, _) = canvas();
        p.polygon(
            &[(30, 20), (80, 20), (55, 40), (80, 60), (30, 60)],
            Ink::Black,
        );
        assert_eq!(p.pixels()[40 * 200 + 70], 255);
        assert_eq!(p.pixels()[40 * 200 + 40], 0);
    }

    #[test]
    fn a_sprite_is_scaled_and_keeps_what_is_under_its_gaps() {
        let (mut c, _) = canvas();
        c.sprite(&[0, 9, 9, 85], 2, Some(9), 40, 40, 5);
        assert_eq!(
            (c.pixels()[40 * 200 + 40], c.pixels()[40 * 200 + 45]),
            (0, 255)
        );
        assert_eq!(
            (c.pixels()[45 * 200 + 40], c.pixels()[49 * 200 + 49]),
            (255, 85)
        );
    }
}
