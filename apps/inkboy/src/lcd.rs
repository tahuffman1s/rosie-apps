//! The console's own screen: the shelf of games and the menus, drawn in the place of the
//! game's picture at the panel's own sharpness (800 by 720 dots), in black and white only,
//! so that it goes to the panel in its quickest mode as the game's picture does. Greys (of
//! pictures) are patterns of black and white dots.

use rosie_app::rosie_ui::canvas::{Canvas, GreyImage};
use rosie_app::rosie_ui::theme::{INK, PAPER};
use rosie_app::rosie_ui::Rect;

use crate::core::{H, W};
use crate::pad;
use crate::pixel;

/// The screen's size, in panel dots.
pub const SW: i32 = W as i32 * pad::SCALE;
pub const SH: i32 = H as i32 * pad::SCALE;

/// The pattern greys are turned into dots by: Tusche's ordered pattern, four by four.
fn pattern() -> &'static tusche::Pattern {
    static PATTERN: std::sync::OnceLock<tusche::Pattern> = std::sync::OnceLock::new();
    PATTERN.get_or_init(tusche::Pattern::bayer4)
}

pub struct Lcd {
    pub c: Canvas,
    /// How much of it is the console's screen, from the top: [`SH`], or less for a
    /// shorter one (the Advance's).
    pub h: i32,
}

impl Default for Lcd {
    fn default() -> Lcd {
        Lcd {
            c: Canvas::new(SW as u32, SH as u32),
            h: SH,
        }
    }
}

fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(x, y, w.max(0) as u32, h.max(0) as u32)
}

impl Lcd {
    pub fn clear(&mut self) {
        self.c.fill(PAPER);
    }

    /// `black`: ink, else paper.
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, black: bool) {
        self.c
            .fill_rect(r(x, y, w, h), if black { INK } else { PAPER });
    }

    /// A line `t` dots wide around `x, y, w, h`.
    pub fn frame(&mut self, x: i32, y: i32, w: i32, h: i32, t: i32) {
        self.rect(x, y, w, t, true);
        self.rect(x, y + h - t, w, t, true);
        self.rect(x, y, t, h, true);
        self.rect(x + w - t, y, t, h, true);
    }

    /// A box to write in, as games draw them: white, a thick black line, white, a thin one;
    /// its corners cut by a step.
    pub fn window(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.rect(x, y, w, h, false);
        self.frame(x, y, w, h, 6);
        self.frame(x + 10, y + 10, w - 20, h - 20, 2);
        for (cx, cy) in [
            (x, y),
            (x + w - 6, y),
            (x, y + h - 6),
            (x + w - 6, y + h - 6),
        ] {
            self.rect(cx, cy, 6, 6, false);
        }
    }

    /// Text from `x, y` (its top), `size` panel dots to a dot of the letters.
    pub fn text(&mut self, s: &str, x: i32, y: i32, size: i32, black: bool) {
        pixel::text_of(
            &mut self.c,
            s,
            x,
            y,
            size,
            if black { INK } else { PAPER },
            true,
        );
    }

    /// Text in the middle of `x .. x + w`.
    pub fn text_mid(&mut self, s: &str, x: i32, w: i32, y: i32, size: i32, black: bool) {
        self.text(s, x + (w - width(s, size)) / 2, y, size, black);
    }

    /// `img` in `x, y, w, h`, its greys as patterns of dots.
    pub fn image(&mut self, img: &GreyImage, x: i32, y: i32, w: i32, h: i32) {
        self.c.draw_image(img, r(x, y, w, h));
        self.dither(x, y, w, h);
    }

    /// `img` in `x, y, w, h` with its greys spread from black to white and darkened, so
    /// that a picture of light colours (a logo) still reads as dots.
    pub fn image_strong(&mut self, img: &GreyImage, x: i32, y: i32, w: i32, h: i32) {
        self.c.draw_image(img, r(x, y, w, h));
        let area = r(x, y, w, h).intersect(&r(0, 0, SW, SH));
        let width = self.c.width as usize;
        let rows = || {
            (area.y..area.bottom()).flat_map(move |yy| {
                (area.x..area.right()).map(move |xx| yy as usize * width + xx as usize)
            })
        };
        // The darkest and the lightest of what is drawn (white is the paper around it).
        let (mut lo, mut hi) = (255u8, 0u8);
        for i in rows() {
            let p = self.c.pixels[i];
            if p < 250 {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        if lo < hi {
            for i in rows() {
                let p = self.c.pixels[i];
                if p < 250 {
                    let v = (p - lo) as f32 / (hi - lo) as f32;
                    self.c.pixels[i] = (v.powf(1.6) * 235.0) as u8;
                }
            }
        }
        self.dither(x, y, w, h);
    }

    /// The console's name as on its front: letters leaning forward, black.
    pub fn slanted(&mut self, s: &str, x: i32, y: i32, size: i32) {
        pixel::slanted(&mut self.c, s, x, y, size, INK, false);
    }

    /// How wide [`slanted`](Self::slanted) text is.
    pub fn slanted_width(s: &str, size: i32) -> i32 {
        pixel::width_of(s, size, false) + 7 * size / 3
    }

    /// A round, puffed-up letter in a black rim (`x, y` its top left): white inside, or
    /// `dotted` (a grey of dots).
    pub fn bubble(&mut self, l: &str, x: i32, y: i32, size: i32, puff: i32, dotted: bool) {
        let fill = if dotted { 0x99 } else { PAPER };
        pixel::bubble(&mut self.c, l, x, y, size, puff, INK, fill);
        if dotted {
            let (w, h) = (
                pixel::width_of(l, size, false) + 2 * puff + 2,
                7 * size + 2 * puff + 2,
            );
            self.dither(x - 1, y - 1, w + 2, h + 2);
        }
    }

    /// How wide a [`bubble`](Self::bubble) letter is.
    pub fn bubble_width(l: &str, size: i32, puff: i32) -> i32 {
        pixel::width_of(l, size, false) + 2 * puff
    }

    /// A shine across what is black in `x, y, w, h`: a band `band` wide leaning as the
    /// letters do, `at` dots from the left, turned white.
    pub fn shine(&mut self, x: i32, y: i32, w: i32, h: i32, at: i32, band: i32) {
        let area = r(x, y, w, h).intersect(&r(0, 0, SW, SH));
        let width = self.c.width as usize;
        for yy in area.y..area.bottom() {
            let lean = (area.bottom() - yy) / 3;
            for xx in area.x..area.right() {
                let d = xx - x - lean - at;
                if (0..band).contains(&d) || (band + 8..band + 8 + band / 3).contains(&d) {
                    let p = &mut self.c.pixels[yy as usize * width + xx as usize];
                    if *p == INK {
                        *p = PAPER;
                    }
                }
            }
        }
    }

    /// A sparkle: a star of four points `r` dots long, round `cx, cy`.
    pub fn sparkle(&mut self, cx: i32, cy: i32, r: i32) {
        if r <= 0 {
            return;
        }
        let t = (r / 5).max(2) & !1;
        self.rect(cx - t / 2, cy - r, t, 2 * r, true);
        self.rect(cx - r, cy - t / 2, 2 * r, t, true);
        let d = r / 2;
        self.rect(cx - d / 2, cy - d / 2, d, d, true);
    }

    /// A picture of the game (greys, of a size a machine has) at `x, y`, `w` by `h`; the
    /// whole screen in the same dots as when it plays.
    pub fn game(&mut self, grey: &[u8], x: i32, y: i32, w: i32, h: i32) {
        if (x, y, w) == (0, 0, SW) && h >= pad::View::for_len(grey.len()).ph as i32 {
            // The whole screen: in the same dots as when the game plays.
            let width = self.c.width as usize;
            pad::paint_at(
                &mut self.c.pixels,
                width,
                (0, 0),
                grey,
                (0, 0, SW as usize, h as usize),
            );
            return;
        }
        let v = pad::View::for_len(grey.len());
        let img = GreyImage {
            width: v.w as u32,
            height: v.h as u32,
            pixels: grey.to_vec(),
        };
        self.image(&img, x, y, w, h);
    }

    /// Greys in `x, y, w, h` as black and white dots.
    fn dither(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let area = r(x, y, w, h).intersect(&r(0, 0, SW, SH));
        let width = self.c.width as usize;
        let pattern = pattern();
        for yy in area.y..area.bottom() {
            for xx in area.x..area.right() {
                let p = &mut self.c.pixels[yy as usize * width + xx as usize];
                *p = pattern.dot(*p, xx as usize, yy as usize);
            }
        }
    }

    /// Lighter: three black dots of four in `x, y, w, h` turn white.
    pub fn lighten(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let area = r(x, y, w, h).intersect(&r(0, 0, SW, SH));
        let width = self.c.width as usize;
        for yy in area.y..area.bottom() {
            for xx in area.x..area.right() {
                if yy % 2 != 0 || xx % 2 != 0 {
                    self.c.pixels[yy as usize * width + xx as usize] = PAPER;
                }
            }
        }
    }

    /// The whole screen lighter: what is behind a box open over it.
    pub fn fade(&mut self) {
        self.lighten(0, 0, SW, SH);
    }
}

/// How wide a text is, in panel dots.
pub fn width(s: &str, size: i32) -> i32 {
    pixel::width_of(s, size, true)
}

/// A text cut to at most `n` letters, ending in "." when it was longer.
pub fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(n.saturating_sub(1)).collect();
        out.push('.');
        out
    }
}

/// Words in lines of at most `n` letters, at most `most` lines.
pub fn wrap(s: &str, n: usize, most: usize) -> Vec<String> {
    pixel::wrap(s, n, most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_is_black_and_white_only() {
        let mut l = Lcd::default();
        l.window(10, 10, 300, 200);
        l.text("HELLO", 40, 40, 4, true);
        let img = GreyImage {
            width: 2,
            height: 2,
            pixels: vec![0, 90, 170, 255],
        };
        l.image(&img, 400, 300, 200, 200);
        // A pale logo still comes out with ink in it.
        let pale = GreyImage {
            width: 2,
            height: 1,
            pixels: vec![200, 240],
        };
        l.clear();
        l.image_strong(&pale, 100, 100, 200, 100);
        let inked = l.c.pixels.iter().filter(|p| **p == INK).count();
        assert!(inked > 200 * 100 / 3, "{inked}");
        let mut grey = vec![128u8; W * H];
        grey[0] = 30;
        l.game(&grey, 0, 400, 160, 144);
        assert!(l.c.pixels.iter().all(|p| *p == INK || *p == PAPER));
        l.game(&grey, 0, 0, SW, SH);
        l.fade();
        assert!(l.c.pixels.iter().all(|p| *p == INK || *p == PAPER));
        assert_eq!(cut("Lantern Cove", 8), "Lantern.");
    }
}
