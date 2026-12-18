//! The engine's picture as black and white dots of the panel.
//!
//! The engine draws 320 by 200 dots, each a colour of its palette. On the panel that is
//! 800 by 500 dots (two and a half panel dots to one of the game's, two and three in
//! turn), every one black or white, so that it can go out in the panel's quickest mode,
//! as Inkboy's picture does (`apps/inkboy`, "The picture on e-ink"):
//!
//! - **Greys are a pattern fixed to the screen.** A dot is black when the game's grey
//!   there is darker than its place in a 4 by 4 ordered pattern (17 greys). The pattern
//!   does not move with the picture: a wall that stands still is the same dots in every
//!   picture, and only what really changed is sent. (Spreading the error from dot to dot
//!   instead makes the whole picture boil at the slightest change.)
//! - **Dots only turn when the grey clearly moved.** A game dot whose grey is within
//!   [`HYSTERESIS`] of the grey its panel dots were last drawn from keeps them. The
//!   engine's lights flicker and its textures shimmer as the view moves by less than a
//!   dot; without this, those small changes turned dots back and forth all over the
//!   screen. A real change (something passes and goes) is drawn from its grey alone, so
//!   a wall is the same dots again once it is uncovered.
//! - **What the game shows, not how it tints it.** The engine tints the whole palette red
//!   when the player is hurt and gold for a pickup: on the panel that would be the whole
//!   screen in a new pattern for a moment, twice. The greys come from the base palette
//!   only, so a hit changes nothing on the screen but the status bar.
//! - **Brighter and starker than the game.** The engine was made for a lit monitor and is
//!   dark; on paper its corridors were a grey checkerboard. Greys are lifted and spread
//!   by a curve ([`Light`], four steps, the third unless changed).

/// The engine's picture.
pub const W: usize = 320;
pub const H: usize = 200;
/// The picture on the panel, in panel dots.
pub const PW: usize = 800;
pub const PH: usize = 500;
/// A tile: 8 by 8 of the game's dots, 20 by 20 of the panel's.
pub const TILE: usize = 8;
pub const PTILE: usize = 20;
pub const COLS: usize = W / TILE;
pub const ROWS: usize = H / TILE;

/// A game dot's grey must move this much for its panel dots to be drawn again.
pub const HYSTERESIS: i32 = 10;

/// The order in which dots turn black as a grey darkens, four by four.
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// How much the greys are lifted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    /// The game's own greys.
    Plain,
    Bright,
    Brighter,
    Brightest,
}

impl Light {
    pub const ALL: [Light; 4] = [
        Light::Plain,
        Light::Bright,
        Light::Brighter,
        Light::Brightest,
    ];

    /// The curve: `(y^power - black) / span`, cut to 0..1. The engine's colours are mostly
    /// dark middle greys (half of a typical view is darker than 14 %); shown as they are,
    /// nearly all of the screen was the same checkerboard of dots. Lifted and spread, a
    /// view has black shadows, white lights and the patterns of the walls between them.
    fn curve(self) -> (f32, f32, f32) {
        match self {
            Light::Plain => (1.0, 0.0, 1.0),
            Light::Bright => (0.7, 0.06, 0.5),
            Light::Brighter => (0.6, 0.10, 0.45),
            Light::Brightest => (0.5, 0.12, 0.40),
        }
    }

    pub fn next(self) -> Light {
        let i = Light::ALL.iter().position(|l| *l == self).unwrap_or(0);
        Light::ALL[(i + 1) % Light::ALL.len()]
    }

    pub fn index(self) -> usize {
        Light::ALL.iter().position(|l| *l == self).unwrap_or(0)
    }

    pub fn from_index(i: usize) -> Light {
        Light::ALL[i.min(Light::ALL.len() - 1)]
    }
}

/// The grey (0 black .. 255 white) of each colour of a palette (768 bytes, RGB).
pub fn greys(palette: &[u8], light: Light) -> [u8; 256] {
    let mut out = [0u8; 256];
    let (p, black, span) = light.curve();
    for (i, g) in out.iter_mut().enumerate() {
        let (r, gr, b) = (
            palette[i * 3] as f32,
            palette[i * 3 + 1] as f32,
            palette[i * 3 + 2] as f32,
        );
        // Rec. 601 luma, as the eye ranks the colours.
        let y = (0.299 * r + 0.587 * gr + 0.114 * b) / 255.0;
        *g = ((y.powf(p) - black) / span * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    out
}

/// The panel dots `from .. to` (across or down) show the game dot `i`: 2.5 a dot.
pub fn span(i: usize) -> (usize, usize) {
    (i * 5 / 2, (i + 1) * 5 / 2)
}

/// The game's dot under a panel dot (across or down).
pub fn game_dot(p: usize) -> usize {
    (2 * p + 1) / 5
}

/// The picture as dots, and what changed since it was last drawn.
pub struct Dots {
    /// The game's last picture, palette indices.
    seen: Vec<u8>,
    /// The panel's dots of the picture, 0 or 255, [`PW`] by [`PH`].
    pub dots: Vec<u8>,
    /// The grey each game dot's panel dots were last drawn from.
    drawn: Vec<u8>,
    /// Tiles whose game dots changed since they were last drawn as panel dots.
    changed: [bool; COLS * ROWS],
    greys: [u8; 256],
    /// The step of every panel dot of a tile: its 4 by 4 pattern's threshold.
    steps: [i32; 16],
}

impl Default for Dots {
    fn default() -> Dots {
        let mut steps = [0; 16];
        for (i, s) in steps.iter_mut().enumerate() {
            // The middle of the step, from 8 to 248.
            *s = BAYER[i / 4][i % 4] as i32 * 16 + 8;
        }
        Dots {
            seen: vec![0; W * H],
            dots: vec![255; PW * PH],
            drawn: vec![255; W * H],
            changed: [true; COLS * ROWS],
            greys: [255; 256],
            steps,
        }
    }
}

impl Dots {
    /// New greys (another palette or light): every tile is drawn again.
    pub fn set_greys(&mut self, greys: [u8; 256]) {
        if greys != self.greys {
            self.greys = greys;
            self.changed = [true; COLS * ROWS];
        }
    }

    /// The game's new picture (palette indices, [`W`] by [`H`]). Returns the tiles that
    /// changed in it: they are drawn as dots with [`draw`](Self::draw) when they go out.
    pub fn look(&mut self, frame: &[u8], out: &mut Vec<usize>) {
        out.clear();
        for ty in 0..ROWS {
            let band = ty * TILE * W..(ty + 1) * TILE * W;
            if frame[band.clone()] == self.seen[band.clone()] {
                // Most pictures change in a few places: a whole row of tiles at once.
                out.extend(
                    (0..COLS)
                        .map(|tx| ty * COLS + tx)
                        .filter(|i| self.changed[*i]),
                );
                continue;
            }
            for tx in 0..COLS {
                let i = ty * COLS + tx;
                let differs = (0..TILE).any(|y| {
                    let o = (ty * TILE + y) * W + tx * TILE;
                    frame[o..o + TILE] != self.seen[o..o + TILE]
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

    /// Draw tile `i` (of [`COLS`] by [`ROWS`]) as panel dots from the last picture looked
    /// at. Returns whether a dot of it turned.
    pub fn draw(&mut self, i: usize) -> bool {
        self.draw_with(i, HYSTERESIS)
    }

    fn draw_with(&mut self, i: usize, hysteresis: i32) -> bool {
        if !self.changed[i] {
            return false;
        }
        self.changed[i] = false;
        let (tx, ty) = (i % COLS, i / COLS);
        let mut turned = false;
        for gy in ty * TILE..(ty + 1) * TILE {
            let (y0, y1) = span(gy);
            for gx in tx * TILE..(tx + 1) * TILE {
                let at = gy * W + gx;
                let g = self.greys[self.seen[at] as usize];
                // A grey that hardly moved since its dots were drawn keeps them.
                if (g as i32 - self.drawn[at] as i32).abs() < hysteresis {
                    continue;
                }
                self.drawn[at] = g;
                let (x0, x1) = span(gx);
                for py in y0..y1 {
                    let steps = &self.steps[(py % 4) * 4..(py % 4) * 4 + 4];
                    for px in x0..x1 {
                        let new = if (g as i32) < steps[px % 4] { 0 } else { 255 };
                        let dot = &mut self.dots[py * PW + px];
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
        for i in 0..COLS * ROWS {
            self.changed[i] = true;
            self.draw_with(i, 1);
        }
    }

    /// Whether tile `i` waits to be drawn.
    pub fn pending(&self, i: usize) -> bool {
        self.changed[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey_palette() -> Vec<u8> {
        (0..256).flat_map(|i| [i as u8; 3]).collect()
    }

    fn dots_with(light: Light) -> Dots {
        let mut d = Dots::default();
        d.set_greys(greys(&grey_palette(), light));
        d
    }

    #[test]
    fn two_and_a_half_dots_a_game_dot_without_gaps() {
        let mut end = 0;
        for i in 0..W {
            let (a, b) = span(i);
            assert_eq!(a, end);
            assert!(b - a == 2 || b - a == 3);
            for p in a..b {
                assert_eq!(game_dot(p), i);
            }
            end = b;
        }
        assert_eq!(end, PW);
        assert_eq!(span(H - 1).1, PH);
    }

    #[test]
    fn a_grey_is_its_share_of_black_dots() {
        for (g, black) in [(0u8, 16), (255, 0), (128, 8), (64, 12)] {
            let mut d = dots_with(Light::Plain);
            let mut out = Vec::new();
            d.look(&vec![g; W * H], &mut out);
            d.draw_all();
            let n = d.dots[..4 * PW]
                .chunks(PW)
                .flat_map(|r| &r[..4])
                .filter(|p| **p == 0)
                .count();
            assert_eq!(n, black, "grey {g}");
        }
    }

    #[test]
    fn only_what_changed_is_looked_at_and_only_turned_dots_count() {
        let mut d = dots_with(Light::Plain);
        let mut out = Vec::new();
        let mut frame = vec![100u8; W * H];
        d.look(&frame, &mut out);
        assert_eq!(out.len(), COLS * ROWS, "the first picture is all new");
        d.draw_all();
        d.look(&frame, &mut out);
        assert!(out.is_empty(), "the same picture again: nothing");
        // One game dot changes a little: its tile is looked at, but no dot turns.
        frame[5 * W + 5] = 103;
        d.look(&frame, &mut out);
        assert_eq!(out, vec![0]);
        assert!(
            !d.draw(0),
            "a grey that hardly moved leaves the dots as they were"
        );
        // A big change turns dots.
        frame[5 * W + 5] = 0;
        d.look(&frame, &mut out);
        assert!(d.draw(0));
        assert!(!d.pending(0));
    }

    #[test]
    fn a_still_wall_keeps_its_dots_when_a_thing_moves_over_it() {
        let mut d = dots_with(Light::Bright);
        let mut out = Vec::new();
        let wall: Vec<u8> = (0..W * H).map(|i| ((i % W) * 255 / W) as u8).collect();
        d.look(&wall, &mut out);
        d.draw_all();
        let before = d.dots.clone();
        let mut f = wall.clone();
        for y in 50..60 {
            for x in 100..110 {
                f[y * W + x] = 0;
            }
        }
        d.look(&f, &mut out);
        out.clone().into_iter().for_each(|i| {
            d.draw(i);
        });
        d.look(&wall, &mut out);
        out.clone().into_iter().for_each(|i| {
            d.draw(i);
        });
        assert_eq!(d.dots, before, "the pattern is fixed to the screen");
    }

    #[test]
    fn light_lifts_the_greys_but_keeps_black_and_white() {
        let p = grey_palette();
        for l in Light::ALL {
            let g = greys(&p, l);
            assert_eq!((g[0], g[255]), (0, 255));
        }
        assert!(greys(&p, Light::Brightest)[60] > greys(&p, Light::Plain)[60] + 40);
        assert_eq!(Light::Brightest.next(), Light::Plain);
    }
}
