//! A picture of greys scaled onto the panel's dots through a pattern.

#[allow(unused_imports)]
use crate::prelude::*;

use crate::pattern::Pattern;

/// How a picture of `w` by `h` dots lies in an area of the screen: each of its dots
/// `num / den` panel dots across and down, starting `x0, y0` into the area and `pw` by
/// `ph` panel dots in all.
///
/// The picture's dot under panel dot `p` (counted from the picture's edge) is
/// `(p * den + phase) / num`. With a whole scale every dot is alike; with a fraction they
/// are of two sizes in turn, and `phase` says which comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub w: usize,
    pub h: usize,
    pub num: usize,
    pub den: usize,
    pub phase: usize,
    pub x0: usize,
    pub y0: usize,
    pub pw: usize,
    pub ph: usize,
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

impl View {
    /// A picture at `num / den` panel dots a dot, at the area's corner.
    pub fn scaled(w: usize, h: usize, num: usize, den: usize) -> View {
        let g = gcd(num, den).max(1);
        let (num, den) = (num / g, den / g);
        View {
            w,
            h,
            num,
            den,
            phase: 0,
            x0: 0,
            y0: 0,
            pw: (w * num).div_ceil(den),
            ph: (h * num).div_ceil(den),
        }
    }

    /// A picture as large as fits an area of `aw` by `ah` panel dots: in the middle
    /// across, at the top.
    pub fn fit(w: usize, h: usize, aw: usize, ah: usize) -> View {
        let (num, den) = if aw * h <= ah * w { (aw, w) } else { (ah, h) };
        let v = View::scaled(w, h, num, den);
        View {
            x0: (aw - v.pw) / 2,
            ..v
        }
    }

    /// The same picture moved to `x0, y0` in its area.
    pub fn at(self, x0: usize, y0: usize) -> View {
        View { x0, y0, ..self }
    }

    pub fn with_phase(self, phase: usize) -> View {
        View { phase, ..self }
    }

    /// The picture's dot under panel dot `p` (from the picture's edge).
    #[inline]
    pub fn dot(&self, p: usize) -> usize {
        (p * self.den + self.phase) / self.num
    }

    /// The panel dots (from, to), from the picture's edge, that show its dot `i`.
    pub fn span(&self, i: usize) -> (usize, usize) {
        let first = |i: usize| (i * self.num).saturating_sub(self.phase).div_ceil(self.den);
        (first(i), first(i + 1))
    }

    /// The picture's dots (from, to) that panel dots `from .. to` of the area touch
    /// across; empty when they show none.
    pub fn dots_across(&self, from: usize, to: usize) -> (usize, usize) {
        self.touched(from, to, self.x0, self.pw, self.w)
    }

    /// As [`dots_across`](Self::dots_across), down.
    pub fn dots_down(&self, from: usize, to: usize) -> (usize, usize) {
        self.touched(from, to, self.y0, self.ph, self.h)
    }

    fn touched(
        &self,
        from: usize,
        to: usize,
        start: usize,
        len: usize,
        n: usize,
    ) -> (usize, usize) {
        let (a, b) = (from.max(start), to.min(start + len));
        if a >= b {
            return (0, 0);
        }
        (self.dot(a - start), (self.dot(b - 1 - start) + 1).min(n))
    }
}

/// Where to paint: the screen's dots (one byte each, `stride` across) and where in them
/// the picture's area starts.
pub struct Target<'a> {
    pub pixels: &'a mut [u8],
    pub stride: usize,
    pub origin: (usize, usize),
}

/// Paint the part `area` (x, y, w, h in panel dots of the picture's area) of the picture
/// `grey` (0 black .. 255 white, laid out by `view`) as black and white dots.
///
/// The pattern lies over the area from `anchor` on: `(0, 0)` fixes it to the area, the
/// view's `(x0, y0)` to the picture. Dots of the area outside the picture are `outside`.
pub fn paint(
    t: &mut Target,
    grey: &[u8],
    view: &View,
    pattern: &Pattern,
    anchor: (usize, usize),
    area: (usize, usize, usize, usize),
    outside: u8,
) {
    paint_levels(t, grey, view, pattern, anchor, area, outside, 2);
}

/// As [`paint`], for a panel mode of `levels` greys evenly from black to white (four: a
/// quick mode of four greys): each dot is the level under its grey or the one over it,
/// by the pattern. A picture of no more greys than the panel has needs no pattern at
/// all and comes out flat.
#[allow(clippy::too_many_arguments)]
pub fn paint_levels(
    t: &mut Target,
    grey: &[u8],
    view: &View,
    pattern: &Pattern,
    anchor: (usize, usize),
    area: (usize, usize, usize, usize),
    outside: u8,
    levels: u8,
) {
    let v = view;
    let (ax, ay, aw, ah) = area;
    let (pw, ph) = (pattern.width(), pattern.height());
    // Where a panel dot of the area is in the pattern.
    let sub = |p: usize, anchor: usize, n: usize| (p + n - anchor % n) % n;
    let k = v.num;
    if levels <= 2
        && v.den == 1
        && v.phase == 0
        && pw == k
        && sub(v.x0, anchor.0, pw) == 0
        && ax >= v.x0
        && ax + aw <= v.x0 + v.pw
        && (ax - v.x0) % k == 0
        && aw % k == 0
    {
        // A whole pattern to each dot of the picture: a row of it at a time.
        for py in ay..ay + ah {
            let o = (t.origin.1 + py) * t.stride + t.origin.0 + ax;
            let row = &mut t.pixels[o..o + aw];
            if py < v.y0 || py >= v.y0 + v.ph {
                row.fill(outside);
                continue;
            }
            let (y, sy) = ((py - v.y0) / k, sub(py, anchor.1, ph));
            let x = (ax - v.x0) / k;
            let dots = &grey[y * v.w + x..y * v.w + x + aw / k];
            for (out, g) in row.chunks_exact_mut(k).zip(dots) {
                out.copy_from_slice(pattern.stamp(*g, sy));
            }
        }
        return;
    }
    // Any other: which dot of the picture each panel dot across shows (none outside it)
    // and where it is in the pattern are worked out once.
    const OUTSIDE: u32 = u32::MAX;
    let across: Vec<(u32, u32)> = (ax..ax + aw)
        .map(|px| {
            let dot = if px < v.x0 || px >= v.x0 + v.pw {
                OUTSIDE
            } else {
                v.dot(px - v.x0).min(v.w - 1) as u32
            };
            (dot, sub(px, anchor.0, pw) as u32)
        })
        .collect();
    for py in ay..ay + ah {
        let o = (t.origin.1 + py) * t.stride + t.origin.0 + ax;
        let row = &mut t.pixels[o..o + aw];
        if py < v.y0 || py >= v.y0 + v.ph {
            row.fill(outside);
            continue;
        }
        let y = v.dot(py - v.y0).min(v.h - 1);
        let src = &grey[y * v.w..(y + 1) * v.w];
        let sy = sub(py, anchor.1, ph);
        let steps = pattern.row(sy);
        for (out, &(dot, s)) in row.iter_mut().zip(&across) {
            *out = if dot == OUTSIDE {
                outside
            } else if levels > 2 {
                pattern.level(src[dot as usize], s as usize, sy, levels)
            } else if (src[dot as usize] as u16) < steps[s as usize] {
                0
            } else {
                255
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each panel dot asked which dot of the picture it shows.
    fn plainly(
        grey: &[u8],
        v: &View,
        p: &Pattern,
        anchor: (usize, usize),
        aw: usize,
        ah: usize,
        outside: u8,
    ) -> Vec<u8> {
        let mut out = vec![7u8; aw * ah];
        for py in 0..ah {
            for px in 0..aw {
                let inside = (v.x0..v.x0 + v.pw).contains(&px) && (v.y0..v.y0 + v.ph).contains(&py);
                out[py * aw + px] = if inside {
                    let g = grey[v.dot(py - v.y0) * v.w + v.dot(px - v.x0)];
                    p.dot(
                        g,
                        px + p.width() * 8 - anchor.0,
                        py + p.height() * 8 - anchor.1,
                    )
                } else {
                    outside
                };
            }
        }
        out
    }

    fn picture(w: usize, h: usize) -> Vec<u8> {
        (0..w * h)
            .map(|i| ((i * 2654435761usize) >> 7) as u8)
            .collect()
    }

    #[test]
    fn every_way_of_painting_gives_the_same_dots() {
        let (aw, ah) = (800, 720);
        let cases = [
            // Five dots a dot, filling the area (the Game Boy's on Inkboy).
            (View::fit(160, 144, aw, ah), Pattern::spread5(), (0, 0), 255),
            // Ten for three (the Advance's), white around.
            (View::fit(240, 160, aw, ah), Pattern::spread5(), (0, 0), 255),
            // Three dots a dot in the middle, the pattern fixed to the picture.
            (
                View::scaled(240, 160, 3, 1).at(40, 26),
                Pattern::centre3(),
                (40, 26),
                0,
            ),
            // Two and a half (Inkfiend's), the short dot first.
            (
                View::scaled(320, 200, 5, 2).with_phase(1),
                Pattern::bayer4(),
                (0, 0),
                255,
            ),
        ];
        for (v, p, anchor, outside) in cases {
            let grey = picture(v.w, v.h);
            let want = plainly(&grey, &v, &p, anchor, aw, ah, outside);
            let mut got = vec![9u8; aw * ah];
            let mut t = Target {
                pixels: &mut got,
                stride: aw,
                origin: (0, 0),
            };
            paint(&mut t, &grey, &v, &p, anchor, (0, 0, aw, ah), outside);
            assert!(got == want, "whole: {v:?}");
            // In parts, as tiles go out: the same dots.
            let mut parts = vec![9u8; aw * ah];
            let mut t = Target {
                pixels: &mut parts,
                stride: aw,
                origin: (0, 0),
            };
            for y in (0..ah).step_by(40) {
                for x in (0..aw).step_by(40) {
                    paint(&mut t, &grey, &v, &p, anchor, (x, y, 40, 40), outside);
                }
            }
            paint(&mut t, &grey, &v, &p, anchor, (3, 7, 111, 93), outside);
            assert!(parts == want, "in parts: {v:?}");
        }
    }

    #[test]
    fn four_greys_of_a_picture_of_four_come_out_flat() {
        // The Game Boy's four shades at five dots a dot, in a mode of four greys.
        let v = View::fit(160, 144, 800, 720);
        let grey: Vec<u8> = (0..160 * 144)
            .map(|i| [0u8, 85, 170, 255][(i / 7) % 4])
            .collect();
        let mut got = vec![9u8; 800 * 720];
        let mut t = Target {
            pixels: &mut got,
            stride: 800,
            origin: (0, 0),
        };
        paint_levels(
            &mut t,
            &grey,
            &v,
            &Pattern::spread5(),
            (0, 0),
            (0, 0, 800, 720),
            255,
            4,
        );
        for (i, p) in got.iter().enumerate() {
            assert_eq!(*p, grey[i / 800 / 5 * 160 + i % 800 / 5], "at {i}");
        }
        // A grey between two of them is a pattern of those two.
        let mid = vec![128u8; 160 * 144];
        let mut t = Target {
            pixels: &mut got,
            stride: 800,
            origin: (0, 0),
        };
        paint_levels(
            &mut t,
            &mid,
            &v,
            &Pattern::spread5(),
            (0, 0),
            (0, 0, 800, 720),
            255,
            4,
        );
        assert!(
            got.iter().all(|p| *p == 85 || *p == 170) && got.contains(&85) && got.contains(&170)
        );
    }

    #[test]
    fn a_view_is_laid_out_as_inkboys_and_inkfiends_are() {
        let gb = View::fit(160, 144, 800, 720);
        assert_eq!(
            (gb.num, gb.den, gb.x0, gb.y0, gb.pw, gb.ph),
            (5, 1, 0, 0, 800, 720)
        );
        let gba = View::fit(240, 160, 800, 720);
        assert_eq!(
            (gba.num, gba.den, gba.x0, gba.y0, gba.pw, gba.ph),
            (10, 3, 0, 0, 800, 534)
        );
        assert_eq!(gba.dots_across(40, 80), (12, 24));
        assert_eq!(gba.dots_down(520, 560), (156, 160));
        assert_eq!(gba.dots_down(560, 600), (0, 0));
        // Inkfiend: two and three panel dots in turn, without gaps.
        let d = View::scaled(320, 200, 5, 2).with_phase(1);
        let mut end = 0;
        for i in 0..320 {
            let (a, b) = d.span(i);
            assert_eq!((a, b), (i * 5 / 2, (i + 1) * 5 / 2));
            assert_eq!(a, end);
            (a..b).for_each(|p| assert_eq!(d.dot(p), (2 * p + 1) / 5));
            end = b;
        }
        assert_eq!((d.pw, d.ph, end), (800, 500, 800));
    }
}
