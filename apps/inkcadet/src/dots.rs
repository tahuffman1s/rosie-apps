//! The table as black and white dots of the panel, and the greys of everything else.
//!
//! The engine draws the table about 375 by 416; here every dot of it is two by two of the
//! panel's, so it can go out in the panel's quickest mode through Tusche: a pattern fixed to
//! the screen, and dots that only turn when the grey under them clearly moved.

use tusche::{Pattern, Surface, View};

use crate::engine::{Drawn, Span};

/// The table's picture: the engine's height, and a width that leaves a column for the
/// plunger beside it on the panel.
pub const W: usize = 376;
pub const H: usize = 416;
/// Panel dots to one of the table's.
pub const SCALE: usize = 2;
pub const PW: usize = W * SCALE;
pub const PH: usize = H * SCALE;
/// A tile: 8 by 8 of the table's dots, 16 by 16 of the panel's.
pub const TILE: usize = 8;
pub const PTILE: usize = TILE * SCALE;

/// A grey must move this much for its panel dots to be drawn again.
const HYSTERESIS: u8 = 10;

/// How much the greys are lifted: the table was drawn for a lit monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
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

    pub fn next(self) -> Light {
        Light::ALL[(self as usize + 1) % 4]
    }

    pub fn from_index(i: usize) -> Light {
        Light::ALL[i.min(3)]
    }

    pub fn name(self) -> &'static str {
        ["As drawn", "Bright", "Brighter", "Brightest"][self as usize]
    }

    /// What each grey becomes: `(y^power - black) / span`.
    pub fn greys(self) -> [u8; 256] {
        let (p, black, span) = [
            (1.0f32, 0.0f32, 1.0f32),
            (0.75, 0.03, 0.75),
            (0.65, 0.06, 0.62),
            (0.55, 0.10, 0.50),
        ][self as usize];
        std::array::from_fn(|i| {
            let y = (i as f32 / 255.0).powf(p);
            ((y - black) / span * 255.0).round().clamp(0.0, 255.0) as u8
        })
    }
}

/// Rec. 601 luma of 0xAARRGGBB, in whole numbers.
#[inline(always)]
pub fn luma(c: u32) -> u8 {
    ((77 * (c >> 16 & 255) + 150 * (c >> 8 & 255) + 29 * (c & 255)) >> 8) as u8
}

/// The table's columns of the engine's picture (`stride` across) as greys, [`W`] by [`H`]:
/// only what was `drawn`, the rest of `out` is as it was. (Turning the whole table grey was
/// nearly all of the work of a look; a rolling ball draws a thousandth of it.) A table wider
/// than [`W`] is narrowed to it, a narrower one stands in the middle.
pub fn table(screen: &[u32], stride: usize, width: usize, drawn: &Drawn, out: &mut [u8]) {
    let width = width.min(stride);
    let (rows, _) = out.as_chunks_mut::<W>();
    for ((row, out), span) in screen.chunks_exact(stride).zip(rows).zip(drawn) {
        let from = span.from.max(0) as usize;
        let to = (span.to.max(0) as usize).min(width);
        if to <= from {
            continue;
        }
        if width > W {
            let row = &row[..width];
            for (x, o) in out.iter_mut().enumerate() {
                *o = luma(row[(2 * x + 1) * width / (2 * W)]);
            }
        } else {
            let at = (W - width) / 2;
            for (o, c) in out[at + from..at + to].iter_mut().zip(&row[from..to]) {
                *o = luma(*c);
            }
        }
    }
}

/// A whole table drawn.
pub const ALL: Drawn = [Span {
    from: 0,
    to: i16::MAX,
}; H];

/// The table's dots on the panel.
pub fn surface(light: Light) -> Surface {
    let mut s = Surface::new(
        View::scaled(W, H, SCALE, 1),
        TILE,
        Pattern::bayer4(),
        HYSTERESIS,
    );
    s.set_greys(light.greys());
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greys_keep_black_and_white_and_get_lighter() {
        for l in Light::ALL {
            let g = l.greys();
            assert_eq!((g[0], g[255]), (0, 255));
            assert!(g.windows(2).all(|w| w[0] <= w[1]));
        }
        assert!(Light::Brightest.greys()[60] > Light::Plain.greys()[60] + 40);
        assert_eq!((luma(0xff_ffffff), luma(0xff_000000)), (255, 0));
    }

    #[test]
    fn a_table_of_any_width_fits() {
        let stride = 600;
        let screen: Vec<u32> = (0..stride * H)
            .map(|i| if i % stride < 440 { 0xffffff } else { 0 })
            .collect();
        let mut out = vec![0; W * H];
        table(&screen, stride, 440, &ALL, &mut out);
        assert!(out.iter().all(|g| *g == 255), "narrowed, whole");
        out.fill(0);
        table(&screen, stride, 370, &ALL, &mut out);
        assert_eq!((out[2], out[3], out[372], out[373]), (0, 255, 255, 0));
        // Only what was drawn.
        out.fill(7);
        let mut drawn = [Span::default(); H];
        drawn[1] = Span { from: 10, to: 12 };
        table(&screen, stride, 370, &drawn, &mut out);
        assert_eq!(out[W + 12..W + 16], [7, 255, 255, 7]);
        assert_eq!(out.iter().filter(|g| **g != 7).count(), 2);
    }
}
