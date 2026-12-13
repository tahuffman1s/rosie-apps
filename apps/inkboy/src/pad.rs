//! The game screen: where the picture and the buttons are, which button a finger is on,
//! and the picture scaled up for the panel.
//!
//! The picture is five panel dots to one game dot. Greys the chosen panel mode cannot show
//! are made of a fixed pattern of the two nearest it can, so a part of the picture that
//! does not change in the game does not change on the panel either.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::text::Text;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::TextAlign;
use rosie_app::rosie_ui::Rect;

use crate::core::{button, H, W};

pub const SCALE: i32 = 5;
/// Where the picture is on the 825 by 1200 screen.
pub const PICTURE: Rect = Rect::new(12, 68, (W as i32 * SCALE) as u32, (H as i32 * SCALE) as u32);

const DPAD: (i32, i32) = (190, 995);
/// How far from its middle the direction pad still answers, and the still spot in the middle.
const DPAD_REACH: i32 = 180;
const DPAD_REST: i32 = 24;
const ARM: i32 = 132;
const ARM_W: i32 = 88;
const A: (i32, i32) = (712, 940);
const B: (i32, i32) = (566, 1040);
const ROUND: i32 = 72;
const ROUND_REACH: i32 = 112;
const MENU: Rect = Rect::new(305, 812, 104, 54);
const FAST: Rect = Rect::new(421, 812, 104, 54);
const SELECT: Rect = Rect::new(305, 1116, 104, 50);
const START: Rect = Rect::new(421, 1116, 104, 50);

/// What a finger at some place means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Game buttons held (bits of [`button`]); may be none.
    Buttons(u8),
    Menu,
    Fast,
}

fn grown(r: Rect, by: i32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2 * by as u32, r.h + 2 * by as u32)
}

fn dist2(p: (i32, i32), x: i32, y: i32) -> i32 {
    (x - p.0).pow(2) + (y - p.1).pow(2)
}

pub fn hit(x: i32, y: i32) -> Hit {
    if PICTURE.contains(x, y) || grown(MENU, 6).contains(x, y) {
        return Hit::Menu;
    }
    if grown(FAST, 6).contains(x, y) {
        return Hit::Fast;
    }
    if grown(SELECT, 10).contains(x, y) {
        return Hit::Buttons(button::SELECT);
    }
    if grown(START, 10).contains(x, y) {
        return Hit::Buttons(button::START);
    }
    let (da, db) = (dist2(A, x, y), dist2(B, x, y));
    if da.min(db) <= ROUND_REACH * ROUND_REACH {
        return Hit::Buttons(if da <= db { button::A } else { button::B });
    }
    let d = dist2(DPAD, x, y);
    if (DPAD_REST * DPAD_REST..=DPAD_REACH * DPAD_REACH).contains(&d) {
        let (dx, dy) = (x - DPAD.0, y - DPAD.1);
        let mut bits = 0;
        // Within about 22 degrees of an axis it is that direction alone; between, both.
        if dx.abs() * 12 >= dy.abs() * 5 {
            bits |= if dx > 0 { button::RIGHT } else { button::LEFT };
        }
        if dy.abs() * 12 >= dx.abs() * 5 {
            bits |= if dy > 0 { button::DOWN } else { button::UP };
        }
        return Hit::Buttons(bits);
    }
    Hit::Buttons(0)
}

fn mid(text: &mut Text, c: &mut Canvas, s: &str, st: &TextStyle, r: Rect) {
    let (_, h) = text.measure(s, st, None, Some(1));
    let y = r.y + (r.h as i32 - h as i32) / 2;
    text.draw(
        c,
        s,
        st,
        Rect::new(r.x, y, r.w, h + h / 4),
        TextAlign::Center,
        Some(1),
    );
}

fn pill(text: &mut Text, c: &mut Canvas, r: Rect, s: &str, on: bool) {
    let rad = r.h as f32 / 2.0;
    if on {
        c.fill_rounded(r, rad, INK);
    } else {
        c.fill_rounded(r, rad, PAPER);
        c.stroke_rounded(Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2), rad, 2.0, INK);
    }
    mid(
        text,
        c,
        s,
        &LABEL.weight(600).color(if on { PAPER } else { INK }),
        r,
    );
}

/// The "Fast" button alone (it changes while playing); returns its place.
pub fn draw_fast(text: &mut Text, c: &mut Canvas, on: bool, speed: u32) -> Rect {
    let label = if on {
        format!("\u{d7}{speed} on")
    } else {
        "Fast".to_string()
    };
    pill(text, c, FAST, &label, on);
    FAST
}

/// Everything on the game screen but the picture.
pub fn draw_frame(text: &mut Text, c: &mut Canvas, name: &str, fast: bool, speed: u32) {
    c.fill(PAPER);
    // Below the top strip, which is Rosie's.
    text.draw(
        c,
        name,
        &LABEL.color(INK_2),
        Rect::new(MARGIN, 40, 825 - 2 * MARGIN as u32, 26),
        TextAlign::Center,
        Some(1),
    );
    c.stroke_rounded(grown(PICTURE, 3), 4.0, 2.0, INK);

    pill(text, c, MENU, "Menu", false);
    draw_fast(text, c, fast, speed);
    pill(text, c, SELECT, "Select", false);
    pill(text, c, START, "Start", false);

    // The direction pad: a cross with an arrow head on each arm.
    let (x, y) = DPAD;
    c.fill_rounded(
        Rect::new(x - ARM, y - ARM_W / 2, 2 * ARM as u32, ARM_W as u32),
        14.0,
        INK,
    );
    c.fill_rounded(
        Rect::new(x - ARM_W / 2, y - ARM, ARM_W as u32, 2 * ARM as u32),
        14.0,
        INK,
    );
    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let (tx, ty) = ((x + dx * (ARM - 30)) as f32, (y + dy * (ARM - 30)) as f32);
        let (px, py) = (dy as f32, dx as f32);
        for (sx, sy) in [(1.0, 1.0), (-1.0, -1.0)] {
            c.line(
                tx + dx as f32 * 12.0,
                ty + dy as f32 * 12.0,
                tx - dx as f32 * 6.0 + px * 18.0 * sx,
                ty - dy as f32 * 6.0 + py * 18.0 * sy,
                5.0,
                PAPER,
            );
        }
    }
    c.fill_circle(x as f32, y as f32, 16.0, INK_2);

    for (at, name) in [(A, "A"), (B, "B")] {
        c.fill_circle(at.0 as f32, at.1 as f32, ROUND as f32, INK);
        let st = TextStyle::new(Family::Sans, 26.0, 700, 1.0).color(PAPER);
        mid(
            text,
            c,
            name,
            &st,
            Rect::new(
                at.0 - ROUND,
                at.1 - ROUND,
                2 * ROUND as u32,
                2 * ROUND as u32,
            ),
        );
    }
}

/// How many greys a way of showing the picture has.
pub const BLACK_WHITE: u32 = 2;
pub const FOUR_GREYS: u32 = 4;
pub const SIXTEEN_GREYS: u32 = 16;

const BAYER: [[u16; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// A grey (white 255) as sixteenths of the steps between `levels` panel greys.
#[inline]
pub fn steps(grey: u8, levels: u32) -> u16 {
    ((grey as u32 * (levels - 1) * 16 + 127) / 255) as u16
}

/// The smallest rectangle of game dots holding every difference between two pictures.
pub fn changed(a: &[u16], b: &[u16]) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (W, H, 0, 0);
    for y in 0..H {
        let (ra, rb) = (&a[y * W..(y + 1) * W], &b[y * W..(y + 1) * W]);
        if ra == rb {
            continue;
        }
        let first = ra.iter().zip(rb).position(|(p, q)| p != q).unwrap_or(0);
        let last = W
            - 1
            - ra.iter()
                .rev()
                .zip(rb.iter().rev())
                .position(|(p, q)| p != q)
                .unwrap_or(0);
        x0 = x0.min(first);
        x1 = x1.max(last);
        y0 = y0.min(y);
        y1 = y;
    }
    (y0 < H).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// Paint game dots `(x, y, w, h)` of `vals` (see [`steps`]) into the screen `pixels`
/// (`width` across), and say which part of the screen that was.
pub fn paint(
    pixels: &mut [u8],
    width: usize,
    vals: &[u16],
    levels: u32,
    area: (usize, usize, usize, usize),
) -> Rect {
    let (gx, gy, gw, gh) = area;
    let top = 255 / (levels - 1) as u16;
    let s = SCALE as usize;
    for y in gy..gy + gh {
        for sub in 0..s {
            let py = PICTURE.y as usize + y * s + sub;
            let bayer = &BAYER[py & 3];
            let row = &mut pixels[py * width..(py + 1) * width];
            for x in gx..gx + gw {
                let v = vals[y * W + x];
                let (base, frac) = (v >> 4, v & 15);
                let px = PICTURE.x as usize + x * s;
                for (i, p) in row[px..px + s].iter_mut().enumerate() {
                    let up = (frac > bayer[(px + i) & 3]) as u16;
                    *p = ((base + up) * top) as u8;
                }
            }
        }
    }
    Rect::new(
        PICTURE.x + (gx as i32) * SCALE,
        PICTURE.y + (gy as i32) * SCALE,
        gw as u32 * SCALE as u32,
        gh as u32 * SCALE as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingers_find_their_buttons() {
        assert_eq!(hit(400, 400), Hit::Menu);
        assert_eq!(hit(350, 840), Hit::Menu);
        assert_eq!(hit(470, 840), Hit::Fast);
        assert_eq!(hit(712, 940), Hit::Buttons(button::A));
        assert_eq!(hit(566, 1040), Hit::Buttons(button::B));
        assert_eq!(hit(470, 1140), Hit::Buttons(button::START));
        assert_eq!(hit(350, 1140), Hit::Buttons(button::SELECT));
        assert_eq!(hit(290, 995), Hit::Buttons(button::RIGHT));
        assert_eq!(hit(90, 1000), Hit::Buttons(button::LEFT));
        assert_eq!(hit(195, 900), Hit::Buttons(button::UP));
        assert_eq!(hit(190, 1100), Hit::Buttons(button::DOWN));
        assert_eq!(hit(270, 915), Hit::Buttons(button::UP | button::RIGHT));
        assert_eq!(hit(190, 995), Hit::Buttons(0));
        assert_eq!(hit(650, 1180), Hit::Buttons(0));
    }

    #[test]
    fn a_grey_is_a_steady_pattern_and_only_what_changed_is_painted() {
        let mut vals = vec![steps(255, BLACK_WHITE); W * H];
        let mut px = vec![7u8; 825 * 1200];
        let all = paint(&mut px, 825, &vals, BLACK_WHITE, (0, 0, W, H));
        assert_eq!(all, PICTURE);
        assert!(px[PICTURE.y as usize * 825 + PICTURE.x as usize..][..800]
            .iter()
            .all(|p| *p == 255));
        assert_eq!(px[(PICTURE.y as usize - 1) * 825 + 20], 7);

        // Mid grey: half the dots black, in black and white.
        let before = vals.clone();
        for y in 10..12 {
            for x in 30..33 {
                vals[y * W + x] = steps(128, BLACK_WHITE);
            }
        }
        let area = changed(&before, &vals).unwrap();
        assert_eq!(area, (30, 10, 3, 2));
        let r = paint(&mut px, 825, &vals, BLACK_WHITE, area);
        assert_eq!(r, Rect::new(12 + 150, 68 + 50, 15, 10));
        let mut black = 0;
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                let p = px[y as usize * 825 + x as usize];
                assert!(p == 0 || p == 255);
                black += (p == 0) as u32;
            }
        }
        assert!((60..=90).contains(&black), "{black} of 150");
        assert_eq!(changed(&vals, &vals), None);

        // With sixteen greys the panel's own levels come out exact.
        let v16 = vec![steps(85, SIXTEEN_GREYS); W * H];
        paint(&mut px, 825, &v16, SIXTEEN_GREYS, (0, 0, 2, 2));
        assert_eq!(px[PICTURE.y as usize * 825 + PICTURE.x as usize], 85);
    }
}
