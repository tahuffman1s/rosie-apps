//! Greys as black and white dots.
//!
//! A [`Pattern`] is a small grid of thresholds laid over the screen again and again: the
//! dot at (x, y) is black when the grey there is below the threshold at
//! (x mod width, y mod height). The pattern is fixed to the screen and not to the picture,
//! so a part of the picture that does not change is the same dots in every picture, and
//! only what really changed needs to go to the panel. (Spreading the error from dot to dot
//! instead makes the whole picture boil at the slightest change.)

#[allow(unused_imports)]
use crate::prelude::*;

/// A grid of thresholds. Greys are 0 (black) to 255 (white); a threshold of 0 is a dot
/// that is never black, one of 256 a dot that always is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    w: usize,
    h: usize,
    t: Vec<u16>,
    /// For each grey, how many dots of the pattern are black.
    count: [u16; 256],
    /// For each count of black dots, the pattern as dots (0 or 255), `w * h` each.
    stamps: Vec<u8>,
}

impl Pattern {
    /// A pattern from its thresholds, row by row.
    pub fn from_thresholds(w: usize, h: usize, t: &[u16]) -> Pattern {
        assert!(
            w > 0 && h > 0 && t.len() == w * h,
            "a pattern is w by h thresholds"
        );
        let n = w * h;
        let mut count = [0u16; 256];
        for (g, c) in count.iter_mut().enumerate() {
            *c = t.iter().filter(|t| (g as u16) < **t).count() as u16;
        }
        // The dots of a count are those of the darkest grey that has it (the same for
        // every grey that has it: a lighter grey only ever takes dots away).
        let mut stamps = vec![255u8; (n + 1) * n];
        for g in (0..256usize).rev() {
            let c = count[g] as usize;
            for (i, t) in t.iter().enumerate() {
                stamps[c * n + i] = if (g as u16) < *t { 0 } else { 255 };
            }
        }
        Pattern {
            w,
            h,
            t: t.to_vec(),
            count,
            stamps,
        }
    }

    /// A pattern from the order of its dots, by steps: with `n` dots, the dot of rank `r`
    /// is black below the grey `(r + 1/2) * 256 / n`. Rank `n - 1` turns black first as a
    /// grey darkens. (With the 4 by 4 ordered pattern: 17 greys, thresholds 8 to 248.)
    pub fn stepped(w: usize, h: usize, ranks: &[u8]) -> Pattern {
        let n = (w * h) as u32;
        let t: Vec<u16> = ranks
            .iter()
            .map(|r| ((*r as u32 * 256 + 128) / n) as u16)
            .collect();
        Pattern::from_thresholds(w, h, &t)
    }

    /// A pattern from the order of its dots, by count: a grey has
    /// `round((255 - grey) * n / 255)` of the `n` dots black, those of the lowest ranks.
    /// Rank 0 turns black first as a grey darkens; white has none and black has all.
    pub fn counted(w: usize, h: usize, ranks: &[u8]) -> Pattern {
        let n = w * h;
        let blacks = |g: usize| ((255 - g) * n + 127) / 255;
        let t: Vec<u16> = ranks
            .iter()
            .map(|r| (0..256).find(|g| blacks(*g) <= *r as usize).unwrap_or(256) as u16)
            .collect();
        Pattern::from_thresholds(w, h, &t)
    }

    /// The 4 by 4 ordered (Bayer) pattern, by steps: 17 greys.
    pub fn bayer4() -> Pattern {
        Pattern::stepped(
            4,
            4,
            &[0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5],
        )
    }

    /// A 5 by 5 pattern, by count (26 greys), whose dots are spread as evenly as can be,
    /// also across its neighbours: found by placing each next dot in the biggest gap. For
    /// a picture shown at five panel dots to one of its own, every dot of the picture is
    /// one whole pattern and its edges stay sharp.
    pub fn spread5() -> Pattern {
        Pattern::counted(
            5,
            5,
            &[
                10, 21, 4, 23, 1, 6, 16, 8, 12, 20, 13, 24, 0, 17, 3, 5, 11, 19, 9, 22, 18, 2, 15,
                7, 14,
            ],
        )
    }

    /// A 3 by 3 pattern, by count (10 greys), from the middle out: for a picture at three
    /// panel dots to one of its own, a grey dot is a mark in its own square.
    pub fn centre3() -> Pattern {
        Pattern::counted(3, 3, &[6, 2, 7, 3, 0, 4, 8, 5, 1])
    }

    /// A pattern of `size` by `size` dots without the ordered pattern's grid: blue
    /// noise, made by void and cluster (Ulichney). Each next dot goes where the dots so
    /// far are thinnest, so every grey is spread evenly and none has a texture of rows
    /// and columns. It is fixed to the screen like any pattern, and the same every time
    /// for a `seed`. Sizes of 16 to 64 suit; the pattern is made when asked for (a
    /// 64 by 64 one takes some milliseconds).
    #[cfg(feature = "std")]
    pub fn blue(size: usize, seed: u64) -> Pattern {
        let n = size * size;
        assert!(
            (4..=128).contains(&size),
            "a blue pattern is 4 to 128 dots a side"
        );
        // How much a dot weighs on another, by how far apart they are, round the edges.
        let reach = |d: usize| {
            let d = d.min(size - d) as f32;
            (-d * d / (2.0 * 1.5 * 1.5)).exp()
        };
        let weigh: Vec<f32> = (0..n).map(|i| reach(i % size) * reach(i / size)).collect();
        // What each place feels of the dots that are set.
        let mut felt = vec![0.0f32; n];
        let mut set = vec![false; n];
        fn put(
            felt: &mut [f32],
            set: &mut [bool],
            weigh: &[f32],
            size: usize,
            at: usize,
            on: bool,
        ) {
            set[at] = on;
            let (ax, ay) = (at % size, at / size);
            for (i, f) in felt.iter_mut().enumerate() {
                let w = weigh[(i / size + size - ay) % size * size + (i % size + size - ax) % size];
                *f += if on { w } else { -w };
            }
        }
        // The set dot in the tightest cluster, or the unset place in the largest void.
        let pick = |felt: &[f32], set: &[bool], cluster: bool| {
            let mut best: Option<usize> = None;
            for i in (0..felt.len()).filter(|i| set[*i] == cluster) {
                if best.is_none_or(|b| {
                    if cluster {
                        felt[i] > felt[b]
                    } else {
                        felt[i] < felt[b]
                    }
                }) {
                    best = Some(i);
                }
            }
            best.unwrap()
        };
        // A tenth of the dots, anywhere; then moved apart until they are evenly spread.
        let mut state = seed | 1;
        let mut first = 0;
        while first < (n / 10).max(1) {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let at = (state % n as u64) as usize;
            if !set[at] {
                put(&mut felt, &mut set, &weigh, size, at, true);
                first += 1;
            }
        }
        loop {
            let tight = pick(&felt, &set, true);
            put(&mut felt, &mut set, &weigh, size, tight, false);
            let void = pick(&felt, &set, false);
            put(&mut felt, &mut set, &weigh, size, void, true);
            if void == tight {
                break;
            }
        }
        // Their order: the first dots, taken away from the tightest cluster on; then
        // the rest, put into the largest void on.
        let mut rank = vec![0u32; n];
        let (start_felt, start_set) = (felt.clone(), set.clone());
        for k in (0..first).rev() {
            let at = pick(&felt, &set, true);
            put(&mut felt, &mut set, &weigh, size, at, false);
            rank[at] = k as u32;
        }
        (felt, set) = (start_felt, start_set);
        for k in first..n {
            let at = pick(&felt, &set, false);
            put(&mut felt, &mut set, &weigh, size, at, true);
            rank[at] = k as u32;
        }
        // The dot of rank r is black for the greys darker than (n - r - 1/2) of n: the
        // first dots are the last to go as a grey lightens. (Black is all black: no dot
        // is light for it.)
        let t: Vec<u16> = rank
            .iter()
            .map(|r| (((2 * (n as u32 - r) - 1) * 128 / n as u32) as u16).max(1))
            .collect();
        Pattern::from_thresholds(size, size, &t)
    }

    /// The same pattern with its ends cut: greys under `black` are all black and greys
    /// from `white` all white, as with a pattern of few steps. (A pattern of many steps
    /// shows a near-black as black with a few light dots, which a picture meant to be
    /// black there does not want.)
    pub fn clamped(&self, black: u8, white: u8) -> Pattern {
        let t: Vec<u16> = self
            .t
            .iter()
            .map(|t| (*t).clamp(black as u16, white as u16))
            .collect();
        Pattern::from_thresholds(self.w, self.h, &t)
    }

    pub fn width(&self) -> usize {
        self.w
    }

    pub fn height(&self) -> usize {
        self.h
    }

    /// The thresholds of the pattern's row `y` (taken mod its height).
    #[inline]
    pub fn row(&self, y: usize) -> &[u16] {
        let y = y % self.h;
        &self.t[y * self.w..(y + 1) * self.w]
    }

    /// Whether the dot at (x, y) is black for `grey`.
    #[inline]
    pub fn black(&self, grey: u8, x: usize, y: usize) -> bool {
        (grey as u16) < self.t[(y % self.h) * self.w + x % self.w]
    }

    /// The dot at (x, y) for `grey`: 0 or 255.
    #[inline]
    pub fn dot(&self, grey: u8, x: usize, y: usize) -> u8 {
        if self.black(grey, x, y) {
            0
        } else {
            255
        }
    }

    /// The dot at (x, y) for `grey` when the panel shows `levels` greys evenly from
    /// black to white (two: black and white; four: the quick mode of four greys): the
    /// nearest level under the grey or the one over it, by the pattern, so that the
    /// greys between the levels are patterns of two neighbouring ones.
    #[inline]
    pub fn level(&self, grey: u8, x: usize, y: usize, levels: u8) -> u8 {
        let steps = levels.max(2) as u16 - 1;
        let scaled = grey as u16 * steps;
        let (under, rest) = (scaled / 255, scaled % 255);
        let up = rest >= self.t[(y % self.h) * self.w + x % self.w];
        ((under + up as u16).min(steps) * 255 / steps) as u8
    }

    /// How many of the pattern's dots are black for `grey`.
    #[inline]
    pub fn blacks(&self, grey: u8) -> usize {
        self.count[grey as usize] as usize
    }

    /// How many greys the pattern tells apart.
    pub fn greys(&self) -> usize {
        let mut seen: Vec<u16> = self.count.to_vec();
        seen.dedup();
        seen.len()
    }

    /// Row `y` (mod the height) of the pattern as dots (0 or 255) for `grey`.
    #[inline]
    pub fn stamp(&self, grey: u8, y: usize) -> &[u8] {
        let o = self.count[grey as usize] as usize * self.w * self.h + (y % self.h) * self.w;
        &self.stamps[o..o + self.w]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ordered_pattern_is_the_games_own() {
        // As Inkfiend and Inkblade have it: black when grey < rank * 16 + 8.
        const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
        let p = Pattern::bayer4();
        for g in 0..=255u8 {
            for y in 0..8 {
                for x in 0..8 {
                    let black = (g as i32) < BAYER[y % 4][x % 4] as i32 * 16 + 8;
                    assert_eq!(p.black(g, x, y), black, "grey {g} at {x},{y}");
                }
            }
        }
        assert_eq!(p.greys(), 17);
        assert_eq!(
            (p.blacks(0), p.blacks(128), p.blacks(64), p.blacks(255)),
            (16, 8, 12, 0)
        );
    }

    #[test]
    fn a_blue_pattern_spreads_every_grey_evenly_without_a_grid() {
        let p = Pattern::blue(32, 7);
        assert_eq!(p, Pattern::blue(32, 7), "the same every time");
        assert_ne!(p, Pattern::blue(32, 8));
        // A grey has its share of black dots.
        for g in [0u8, 32, 64, 128, 192, 224, 255] {
            let want = (255 - g as usize) * 1024 / 255;
            assert!(
                p.blacks(g).abs_diff(want) <= 6,
                "grey {g}: {} of {want}",
                p.blacks(g)
            );
        }
        assert!(p.greys() > 250);
        assert_eq!(
            (p.blacks(0), p.blacks(255)),
            (1024, 0),
            "black is black and white is white"
        );
        // Evenly: at a light grey no two black dots touch, round the edges too; at a
        // dark one no two white dots.
        for (g, ink) in [(224u8, true), (32, false)] {
            for y in 0..32 {
                for x in 0..32 {
                    if p.black(g, x, y) == ink {
                        let near = (0..9)
                            .filter(|k| {
                                *k != 4 && p.black(g, x + 31 + k % 3, y + 31 + k / 3) == ink
                            })
                            .count();
                        assert_eq!(near, 0, "grey {g}: dots touch at {x},{y}");
                    }
                }
            }
        }
        // No grid: the ordered pattern's half grey is the same in every row but one
        // step; a blue pattern's rows are all different.
        let rows: std::collections::HashSet<Vec<bool>> = (0..32)
            .map(|y| (0..32).map(|x| p.black(128, x, y)).collect())
            .collect();
        assert!(rows.len() > 28, "{} different rows", rows.len());
    }

    #[test]
    fn more_levels_are_patterns_of_two_neighbouring_greys() {
        let p = Pattern::bayer4();
        for g in 0..=255u8 {
            for (x, y) in [(0, 0), (1, 2), (3, 3), (2, 1)] {
                // Two levels are black and white as ever (but for white itself).
                if g < 255 {
                    assert_eq!(p.level(g, x, y, 2), p.dot(g, x, y), "grey {g}");
                }
                let four = p.level(g, x, y, 4);
                assert!(
                    four % 85 == 0 && four.abs_diff(g) <= 85,
                    "grey {g} as {four}"
                );
            }
            // On the whole a grey is itself.
            let mean: u32 = (0..16)
                .map(|k| p.level(g, k % 4, k / 4, 4) as u32)
                .sum::<u32>()
                / 16;
            assert!(
                mean.abs_diff(g as u32) <= 6,
                "grey {g} is {mean} on the whole"
            );
        }
        assert_eq!(
            (
                p.level(0, 0, 0, 4),
                p.level(85, 1, 1, 4),
                p.level(170, 2, 0, 4),
                p.level(255, 3, 3, 4)
            ),
            (0, 85, 170, 255)
        );
    }

    #[test]
    fn the_counted_patterns_are_inkboys_own() {
        const DITHER: [[u8; 5]; 5] = [
            [10, 21, 4, 23, 1],
            [6, 16, 8, 12, 20],
            [13, 24, 0, 17, 3],
            [5, 11, 19, 9, 22],
            [18, 2, 15, 7, 14],
        ];
        const DITHER3: [[u8; 3]; 3] = [[6, 2, 7], [3, 0, 4], [8, 5, 1]];
        let (p5, p3) = (Pattern::spread5(), Pattern::centre3());
        for g in 0..=255u8 {
            let blacks = ((255 - g as usize) * 25 + 127) / 255;
            let blacks3 = ((255 - g as usize) * 9 + 127) / 255;
            assert_eq!(p5.blacks(g), blacks);
            assert_eq!(p3.blacks(g), blacks3);
            for y in 0..5 {
                for x in 0..5 {
                    assert_eq!(
                        p5.black(g, x, y),
                        (DITHER[y][x] as usize) < blacks,
                        "grey {g}"
                    );
                    assert_eq!(p5.stamp(g, y)[x], p5.dot(g, x, y));
                }
            }
            for y in 0..3 {
                for x in 0..3 {
                    assert_eq!(
                        p3.black(g, x, y),
                        (DITHER3[y][x] as usize) < blacks3,
                        "grey {g}"
                    );
                }
            }
        }
        assert_eq!((p5.greys(), p3.greys()), (26, 10));
    }
}
