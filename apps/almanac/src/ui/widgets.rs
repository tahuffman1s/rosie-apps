//! Widgets drawn by hand: the moon, and the sun's way through the day.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx, TextAlign, Widget};
use rosie_app::rosie_ui::Rect;

use crate::sky::{sun_altitude, SUN_EDGE};

const ZERO: Rect = Rect::new(0, 0, 0, 0);

// ---------------------------------------------------------------- the moon

/// The dark plains seen with the naked eye: place and size in parts of the radius (x to the
/// right, y down, north up).
const SEAS: [(f32, f32, f32); 9] = [
    (-0.28, -0.45, 0.27),
    (0.20, -0.38, 0.19),
    (0.36, -0.12, 0.21),
    (0.66, -0.28, 0.12),
    (0.58, 0.10, 0.17),
    (0.40, 0.26, 0.10),
    (-0.58, -0.08, 0.27),
    (-0.25, 0.32, 0.17),
    (-0.58, 0.34, 0.11),
];

/// Whether the point (x, y) of the disc (parts of the radius, north up) is in the dark, with
/// the moon `elongation` degrees ahead of the sun.
fn dark(elongation: f64, x: f32, y: f32) -> bool {
    let half = (1.0 - y * y).max(0.0).sqrt();
    let edge = elongation.to_radians().cos() as f32 * half;
    // Waxing, the light comes from the right; waning, from the left.
    if elongation < 180.0 {
        x < edge
    } else {
        x > -edge
    }
}

/// The moon as it stands in the sky.
pub struct MoonView {
    elongation: f64,
    /// Seen from the southern half of the world it is upside down.
    south: bool,
    size: u32,
    r: Rect,
}

pub fn moon(elongation: f64, south: bool, size: u32) -> MoonView {
    MoonView {
        elongation,
        south,
        size,
        r: ZERO,
    }
}

impl MoonView {
    /// How much of each pixel of a `d` by `d` square `inside` covers, 0 to 255.
    fn mask(&self, d: u32, inside: impl Fn(f32, f32) -> bool) -> Vec<u8> {
        const N: u32 = 4;
        let flip = if self.south { -1.0 } else { 1.0 };
        let at = |p: u32, s: u32| {
            ((p as f32 + (s as f32 + 0.5) / N as f32) * 2.0 / d as f32 - 1.0) * flip
        };
        let mut out = Vec::with_capacity((d * d) as usize);
        for y in 0..d {
            for x in 0..d {
                let mut n = 0;
                for i in 0..N * N {
                    let (px, py) = (at(x, i % N), at(y, i / N));
                    n += u32::from(px * px + py * py <= 1.0 && inside(px, py));
                }
                out.push((n * 255 / (N * N)) as u8);
            }
        }
        out
    }
}

impl<M> Widget<M> for MoonView {
    fn measure(&mut self, _: &mut Ctx, _: u32, _: u32) -> (u32, u32) {
        (self.size, self.size)
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, _: &mut Ctx, c: &mut Canvas) {
        let d = self.size.min(self.r.w).min(self.r.h);
        let (x, y) = (
            self.r.x + (self.r.w - d) as i32 / 2,
            self.r.y + (self.r.h - d) as i32 / 2,
        );
        let sea = |px: f32, py: f32| {
            SEAS.iter()
                .any(|(sx, sy, r)| (px - sx).powi(2) + (py - sy).powi(2) <= r * r)
        };
        c.blend_mask(x, y, d, d, &self.mask(d, |_, _| true), PAPER);
        c.blend_mask(x, y, d, d, &self.mask(d, sea), FILL);
        c.blend_mask(
            x,
            y,
            d,
            d,
            &self.mask(d, |px, py| dark(self.elongation, px, py)),
            INK_2,
        );
        let (rad, width) = (d as f32 / 2.0, if d > 100 { 3.0 } else { 2.0 });
        c.stroke_circle(
            x as f32 + rad,
            y as f32 + rad,
            rad - width / 2.0,
            width,
            INK,
        );
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

// ---------------------------------------------------------------- the sun

const LABELS_H: u32 = 30;
const POINTS: usize = 144;

/// The height of the sun from one midnight to the next, day above the horizon and night under
/// it, with the sun where it is `now`.
pub struct SunPath {
    /// Heights in degrees over the horizon the sun rises on.
    heights: Vec<f64>,
    now: Option<(f32, f64)>,
    labels: [String; 3],
    r: Rect,
}

/// `labels` are written under 6, 12 and 18 o'clock.
pub fn sun_path(
    from: i64,
    to: i64,
    at: (f64, f64),
    now: Option<i64>,
    labels: [String; 3],
) -> SunPath {
    let height = |t: f64| sun_altitude(t, at) - SUN_EDGE;
    let span = (to - from) as f64;
    SunPath {
        heights: (0..=POINTS)
            .map(|i| height(from as f64 + span * i as f64 / POINTS as f64))
            .collect(),
        now: now
            .filter(|t| (from..to).contains(t))
            .map(|t| (((t - from) as f64 / span) as f32, height(t as f64))),
        labels,
        r: ZERO,
    }
}

impl<M> Widget<M> for SunPath {
    fn measure(&mut self, _: &mut Ctx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, max_h.min(210))
    }
    fn layout(&mut self, _: &mut Ctx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut Ctx, c: &mut Canvas) {
        let r = self.r;
        const DOT: f32 = 13.0;
        // The same scale above and below the horizon; room for the sun at the very top.
        let top = self.heights.iter().copied().fold(5.0, f64::max);
        let bottom = self.heights.iter().copied().fold(-5.0, f64::min);
        let room = r.h.saturating_sub(LABELS_H) as f64 - 2.0 * f64::from(DOT);
        let y = |h: f64| r.y as f32 + DOT + ((top - h) / (top - bottom) * room) as f32;
        let x = |part: f32| r.x as f32 + part * r.w as f32;
        let horizon = y(0.0);
        let part = |i: usize| i as f32 / POINTS as f32;
        // Daylight, a column of pixels at a time.
        for px in 0..r.w {
            let p = px as f32 / r.w as f32 * POINTS as f32;
            let i = (p as usize).min(POINTS - 1);
            let h =
                self.heights[i] + (self.heights[i + 1] - self.heights[i]) * f64::from(p - i as f32);
            if h > 0.0 {
                let t = y(h);
                c.fill_rect(
                    Rect::new(r.x + px as i32, t as i32, 1, (horizon - t).max(0.0) as u32),
                    FILL,
                );
            }
        }
        c.line(r.x as f32, horizon, r.right() as f32, horizon, 2.0, INK);
        for i in 0..POINTS {
            let (a, b) = (self.heights[i], self.heights[i + 1]);
            let (width, grey) = if a + b > 0.0 {
                (3.0, INK)
            } else {
                (2.0, INK_3)
            };
            c.line(x(part(i)), y(a), x(part(i + 1)), y(b), width, grey);
        }
        for (i, l) in self.labels.iter().enumerate() {
            let mid = x((i + 1) as f32 / 4.0) as i32;
            c.line(
                mid as f32,
                horizon - 5.0,
                mid as f32,
                horizon + 5.0,
                2.0,
                INK,
            );
            cx.text.draw(
                c,
                l,
                &CAPTION,
                Rect::new(mid - 80, r.bottom() - LABELS_H as i32 + 2, 160, LABELS_H),
                TextAlign::Center,
                Some(1),
            );
        }
        if let Some((p, h)) = self.now {
            c.fill_circle(x(p), y(h), DOT, PAPER);
            if h > 0.0 {
                c.fill_circle(x(p), y(h), DOT - 3.0, INK);
            } else {
                c.stroke_circle(x(p), y(h), DOT - 4.0, 3.0, INK);
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_comes_from_the_right_side() {
        assert!(dark(0.0, 0.0, 0.0) && dark(1.0, 0.9, 0.0), "new");
        assert!(
            !dark(45.0, 0.9, 0.0) && dark(45.0, 0.0, 0.0),
            "waxing crescent"
        );
        assert!(
            !dark(135.0, 0.0, 0.0) && dark(135.0, -0.9, 0.0),
            "waxing gibbous"
        );
        assert!(!dark(180.0, 0.9, 0.0) && !dark(180.0, -0.9, 0.0), "full");
        assert!(
            !dark(225.0, 0.0, 0.0) && dark(225.0, 0.9, 0.0),
            "waning gibbous"
        );
        assert!(
            !dark(315.0, -0.9, 0.0) && dark(315.0, 0.0, 0.0),
            "waning crescent"
        );
    }

    #[test]
    fn as_much_of_the_disc_is_light_as_is_said() {
        for e in [20.0f64, 60.0, 90.0, 150.0, 200.0, 300.0] {
            let m = moon(e, false, 200);
            let sum = |v: Vec<u8>| v.iter().map(|b| f64::from(*b)).sum::<f64>();
            let lit = 1.0 - sum(m.mask(200, |x, y| dark(e, x, y))) / sum(m.mask(200, |_, _| true));
            assert!(
                (lit - (1.0 - e.to_radians().cos()) / 2.0).abs() < 0.01,
                "{e}: {lit}"
            );
        }
    }
}
