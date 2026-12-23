//! A picture kept between looks: which tiles changed, and whether a dot really turned.
//!
//! A [`Surface`] is given the program's picture at every look ([`look`](Surface::look))
//! and says which tiles changed in it. A tile is turned into panel dots only when it goes
//! out ([`draw`](Surface::draw)), which says whether a dot of it turned at all:
//!
//! - **Dots only turn when the grey clearly moved.** A dot of the picture whose grey is
//!   within the surface's hysteresis of the grey its panel dots were last drawn from keeps
//!   them. Lights that flicker and textures that shimmer by less than a dot would
//!   otherwise turn dots back and forth all over the screen. A real change is drawn from
//!   its grey alone, so a wall is the same dots again once what passed it has gone.
//! - **Values, not greys.** The picture is one byte a dot, looked up in a table of greys
//!   ([`set_greys`](Surface::set_greys)): a palette, a brightness curve, or nothing.

#[allow(unused_imports)]
use crate::prelude::*;

use crate::paint::View;
use crate::pattern::Pattern;
use crate::tiles::Grid;

pub struct Surface {
    view: View,
    /// A tile's side, in dots of the picture.
    tile: usize,
    grid: Grid,
    pattern: Pattern,
    hysteresis: i32,
    /// How many greys the dots are of (two: black and white).
    levels: u8,
    /// The program's last picture.
    seen: Vec<u8>,
    /// The panel's dots of the picture, 0 or 255, `view.pw` by `view.ph`.
    dots: Vec<u8>,
    /// The grey each dot of the picture's panel dots were last drawn from.
    drawn: Vec<u8>,
    /// Tiles that changed since they were last drawn as panel dots.
    changed: Vec<bool>,
    /// Tiles to be drawn with every dot by its grey alone (the pattern or the greys the
    /// panel shows changed).
    afresh: Vec<bool>,
    greys: [u8; 256],
}

impl Surface {
    /// A surface for the picture `view` lays out (its place in an area is not used), cut
    /// into tiles of `tile` by `tile` of its dots. It starts white, with every tile to be
    /// drawn, and with every value white until [`set_greys`](Self::set_greys).
    pub fn new(view: View, tile: usize, pattern: Pattern, hysteresis: u8) -> Surface {
        assert!(
            tile > 0 && view.w % tile == 0 && view.h % tile == 0,
            "whole tiles only"
        );
        let grid = Grid::new(view.w / tile, view.h / tile);
        Surface {
            view,
            tile,
            grid,
            pattern,
            hysteresis: hysteresis as i32,
            levels: 2,
            seen: vec![0; view.w * view.h],
            dots: vec![255; view.pw * view.ph],
            drawn: vec![255; view.w * view.h],
            changed: vec![true; grid.len()],
            afresh: vec![false; grid.len()],
            greys: [255; 256],
        }
    }

    /// How many greys the dots are of, evenly from black to white: two (black and
    /// white) unless set; four for a panel's quick mode of four greys. Every tile is
    /// drawn again.
    pub fn set_levels(&mut self, levels: u8) {
        if levels.max(2) != self.levels {
            self.levels = levels.max(2);
            self.changed.fill(true);

            self.afresh.fill(true);
        }
    }

    /// The pattern the dots are drawn by from now on. Every tile is drawn again.
    pub fn set_pattern(&mut self, pattern: Pattern) {
        self.pattern = pattern;
        self.changed.fill(true);
        self.afresh.fill(true);
    }

    pub fn grid(&self) -> Grid {
        self.grid
    }

    /// The picture as panel dots, 0 or 255, [`width`](Self::width) across.
    pub fn dots(&self) -> &[u8] {
        &self.dots
    }

    pub fn width(&self) -> usize {
        self.view.pw
    }

    pub fn height(&self) -> usize {
        self.view.ph
    }

    /// Tile `i` in panel dots of the picture: x, y, w, h.
    pub fn tile_rect(&self, i: usize) -> (usize, usize, usize, usize) {
        let (tx, ty) = (i % self.grid.cols, i / self.grid.cols);
        let (x0, x1) = (
            self.view.span(tx * self.tile).0,
            self.view.span((tx + 1) * self.tile).0,
        );
        let (y0, y1) = (
            self.view.span(ty * self.tile).0,
            self.view.span((ty + 1) * self.tile).0,
        );
        (x0, y0, x1 - x0, y1 - y0)
    }

    /// The identity: the picture's values are its greys.
    pub fn plain_greys() -> [u8; 256] {
        core::array::from_fn(|i| i as u8)
    }

    /// The grey (0 black .. 255 white) of each value. New greys: every tile is drawn
    /// again.
    pub fn set_greys(&mut self, greys: [u8; 256]) {
        if greys != self.greys {
            self.greys = greys;
            self.changed.fill(true);
        }
    }

    /// The program's new picture. `out` gets the tiles that wait to be drawn: those that
    /// changed in it or before it.
    pub fn look(&mut self, frame: &[u8], out: &mut Vec<usize>) {
        let (w, tile, cols) = (self.view.w, self.tile, self.grid.cols);
        out.clear();
        for ty in 0..self.grid.rows {
            let band = ty * tile * w..(ty + 1) * tile * w;
            if frame[band.clone()] == self.seen[band.clone()] {
                // Most pictures change in a few places: a whole row of tiles at once.
                out.extend(
                    (0..cols)
                        .map(|tx| ty * cols + tx)
                        .filter(|i| self.changed[*i]),
                );
                continue;
            }
            for tx in 0..cols {
                let i = ty * cols + tx;
                let differs = (0..tile).any(|y| {
                    let o = (ty * tile + y) * w + tx * tile;
                    frame[o..o + tile] != self.seen[o..o + tile]
                });
                if differs {
                    self.changed[i] = true;
                }
                if self.changed[i] {
                    out.push(i);
                }
            }
            self.seen[band.clone()].copy_from_slice(&frame[band]);
        }
    }

    /// Draw tile `i` as panel dots from the last picture looked at. Returns whether a dot
    /// of it turned.
    pub fn draw(&mut self, i: usize) -> bool {
        let afresh = core::mem::take(&mut self.afresh[i]);
        self.draw_with(i, if afresh { 0 } else { self.hysteresis })
    }

    fn draw_with(&mut self, i: usize, hysteresis: i32) -> bool {
        if !self.changed[i] {
            return false;
        }
        self.changed[i] = false;
        let (w, pw, tile) = (self.view.w, self.view.pw, self.tile);
        let (tx, ty) = (i % self.grid.cols, i / self.grid.cols);
        let pat = self.pattern.width();
        let mut turned = false;
        for gy in ty * tile..(ty + 1) * tile {
            let (y0, y1) = self.view.span(gy);
            for gx in tx * tile..(tx + 1) * tile {
                let at = gy * w + gx;
                let g = self.greys[self.seen[at] as usize];
                // A grey that hardly moved since its dots were drawn keeps them.
                if (g as i32 - self.drawn[at] as i32).abs() < hysteresis {
                    continue;
                }
                self.drawn[at] = g;
                let (x0, x1) = self.view.span(gx);
                for py in y0..y1 {
                    let steps = self.pattern.row(py);
                    for px in x0..x1 {
                        let new = match self.levels {
                            2 => (g as u16 >= steps[px % pat]) as u8 * 255,
                            n => self.pattern.level(g, px, py, n),
                        };
                        let dot = &mut self.dots[py * pw + px];
                        if *dot != new {
                            *dot = new;
                            turned = true;
                        }
                    }
                }
            }
        }
        turned
    }

    /// Every tile drawn whole, now, each dot by its grey alone (as from a blank screen).
    pub fn draw_all(&mut self) {
        for i in 0..self.grid.len() {
            self.changed[i] = true;
            self.draw_with(i, 1);
        }
    }

    /// Whether tile `i` waits to be drawn.
    pub fn pending(&self, i: usize) -> bool {
        self.changed[i]
    }

    /// Copy tile `i`'s dots into a screen (`stride` across) whose picture starts at
    /// `origin`.
    pub fn blit(&self, i: usize, pixels: &mut [u8], stride: usize, origin: (usize, usize)) {
        let (x, y, w, h) = self.tile_rect(i);
        for row in y..y + h {
            let o = (origin.1 + row) * stride + origin.0 + x;
            pixels[o..o + w]
                .copy_from_slice(&self.dots[row * self.view.pw + x..row * self.view.pw + x + w]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 320;
    const H: usize = 200;

    fn surface() -> Surface {
        let mut s = Surface::new(
            View::scaled(W, H, 5, 2).with_phase(1),
            8,
            Pattern::bayer4(),
            10,
        );
        s.set_greys(Surface::plain_greys());
        s
    }

    #[test]
    fn a_grey_is_its_share_of_black_dots() {
        for (g, black) in [(0u8, 16), (255, 0), (128, 8), (64, 12)] {
            let mut d = surface();
            let mut out = Vec::new();
            d.look(&vec![g; W * H], &mut out);
            d.draw_all();
            let n = d.dots()[..4 * 800]
                .chunks(800)
                .flat_map(|r| &r[..4])
                .filter(|p| **p == 0)
                .count();
            assert_eq!(n, black, "grey {g}");
        }
    }

    #[test]
    fn only_what_changed_is_looked_at_and_only_turned_dots_count() {
        let mut d = surface();
        assert_eq!(
            (d.grid(), d.width(), d.height(), d.tile_rect(41)),
            (Grid::new(40, 25), 800, 500, (20, 20, 20, 20))
        );
        let mut out = Vec::new();
        let mut frame = vec![100u8; W * H];
        d.look(&frame, &mut out);
        assert_eq!(out.len(), 1000, "the first picture is all new");
        d.draw_all();
        d.look(&frame, &mut out);
        assert!(out.is_empty(), "the same picture again: nothing");
        frame[5 * W + 5] = 103;
        d.look(&frame, &mut out);
        assert_eq!(out, vec![0]);
        assert!(
            !d.draw(0),
            "a grey that hardly moved leaves the dots as they were"
        );
        frame[5 * W + 5] = 0;
        d.look(&frame, &mut out);
        assert!(d.draw(0));
        assert!(!d.pending(0));
    }

    #[test]
    fn four_greys_and_another_pattern_draw_every_tile_again() {
        let mut d = surface();
        let mut out = Vec::new();
        d.look(&vec![128u8; W * H], &mut out);
        d.draw_all();
        assert!(d.dots().iter().all(|p| *p == 0 || *p == 255));
        d.set_levels(4);
        d.look(&vec![128u8; W * H], &mut out);
        assert_eq!(out.len(), 1000);
        assert!(
            out.clone().into_iter().all(|i| d.draw(i)),
            "the same grey, in other dots"
        );
        assert!(d.dots().iter().all(|p| *p == 85 || *p == 170));
        d.set_levels(2);
        d.set_pattern(Pattern::blue(16, 1));
        d.look(&vec![128u8; W * H], &mut out);
        out.clone().into_iter().for_each(|i| {
            d.draw(i);
        });
        let black = d.dots().iter().filter(|p| **p == 0).count();
        assert!(black.abs_diff(800 * 500 / 2) < 4000, "{black}");
    }

    #[test]
    fn a_still_wall_keeps_its_dots_when_a_thing_moves_over_it() {
        let mut d = surface();
        let mut out = Vec::new();
        let wall: Vec<u8> = (0..W * H).map(|i| ((i % W) * 255 / W) as u8).collect();
        d.look(&wall, &mut out);
        d.draw_all();
        let before = d.dots().to_vec();
        let mut f = wall.clone();
        for y in 50..60 {
            f[y * W + 100..y * W + 110].fill(0);
        }
        for pic in [&f, &wall] {
            d.look(pic, &mut out);
            out.clone().into_iter().for_each(|i| {
                d.draw(i);
            });
        }
        assert_eq!(d.dots(), before, "the pattern is fixed to the screen");
    }
}
