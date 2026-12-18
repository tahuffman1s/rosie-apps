//! The game screen: where the picture and the buttons are, which button a finger is on,
//! and the picture scaled up for the panel.
//!
//! The picture is five panel dots to one game dot. Greys the chosen panel mode cannot show
//! are made of a fixed pattern of the two nearest it can, so a part of the picture that
//! does not change in the game does not change on the panel either.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::text::Text;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::Rect;

use crate::core::{button, H, W};
use crate::pixel;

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

/// A small button with a word on it: black while it is on.
fn key(c: &mut Canvas, r: Rect, s: &str, on: bool) {
    c.fill_rect(r, PAPER);
    if on {
        pixel::block(c, r, 4, INK);
    } else {
        pixel::raised(c, r, 4, PAPER);
    }
    let face = Rect::new(r.x, r.y, r.w - 4, r.h - 4);
    pixel::mid_of(
        c,
        s,
        if on { r } else { face },
        2,
        if on { PAPER } else { INK },
        true,
    );
}

/// The "Fast" button alone (it changes while playing); returns its place.
pub fn draw_fast(_text: &mut Text, c: &mut Canvas, on: bool, speed: u32) -> Rect {
    if on {
        key(c, FAST, &format!("\u{d7}{speed} ON"), true);
    } else {
        key(c, FAST, "FAST", false);
    }
    FAST
}

/// Everything on the game screen but the picture: the front of a console.
pub fn draw_frame(text: &mut Text, c: &mut Canvas, name: &str, fast: bool, speed: u32) {
    c.fill(PAPER);
    // Below the top strip, which is Rosie's: the game's name between two rows of dots.
    let cols = (825 - 2 * MARGIN) / (7 * 2) - 8;
    let shown = pixel::wrap(name, cols as usize, 1);
    let shown = shown.first().map_or("", |s| s.as_str());
    let w = pixel::width_of(shown, 2, true);
    let x = (825 - w) / 2;
    pixel::text_of(c, shown, x, 46, 2, INK, true);
    pixel::dotted(c, MARGIN, 51, x - MARGIN - 12, 4, INK_3);
    pixel::dotted(c, x + w + 14, 51, 825 - MARGIN - x - w - 14, 4, INK_3);
    // The screen's bezel.
    pixel::frame(c, grown(PICTURE, 4), 4, INK, PAPER);

    key(c, MENU, "MENU", false);
    draw_fast(text, c, fast, speed);
    key(c, SELECT, "SELECT", false);
    key(c, START, "START", false);

    // The direction pad: a cross of square dots with a pointer on each arm, standing on
    // its shadow.
    let (x, y) = DPAD;
    let cross = |c: &mut Canvas, dx: i32, dy: i32, grey: u8| {
        let across = Rect::new(
            x - ARM + dx,
            y - ARM_W / 2 + dy,
            2 * ARM as u32,
            ARM_W as u32,
        );
        let down = Rect::new(
            x - ARM_W / 2 + dx,
            y - ARM + dy,
            ARM_W as u32,
            2 * ARM as u32,
        );
        pixel::block(c, across, 8, grey);
        pixel::block(c, down, 8, grey);
    };
    cross(c, 8, 8, LINE);
    cross(c, 0, 0, INK);
    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        // A pointer of five steps, widest towards the middle.
        let (tx, ty) = (x + dx * (ARM - 26), y + dy * (ARM - 26));
        for step in 0..5 {
            let half = (5 - step) * 6;
            let along = (step - 2) * 6;
            let r = if dx != 0 {
                Rect::new(tx + dx * along - 3, ty - half, 6, 2 * half as u32)
            } else {
                Rect::new(tx - half, ty + dy * along - 3, 2 * half as u32, 6)
            };
            c.fill_rect(r, PAPER);
        }
    }
    pixel::checker(c, Rect::new(x - 16, y - 16, 32, 32), 8, INK, INK_3);

    for (at, name) in [(A, "A"), (B, "B")] {
        pixel::disc(c, at.0 + 8, at.1 + 8, ROUND, 8, LINE);
        pixel::disc(c, at.0, at.1, ROUND, 8, INK);
        let side = 2 * ROUND as u32;
        pixel::mid_of(
            c,
            name,
            Rect::new(at.0 - ROUND, at.1 - ROUND, side, side),
            7,
            PAPER,
            true,
        );
    }
}

/// The order in which the 25 panel dots of one game dot turn black as its grey darkens:
/// spread as evenly as can be, also across neighbouring game dots (each game dot has the
/// same pattern, so it tiles). Found by placing each next dot in the biggest gap.
const DITHER: [[u8; 5]; 5] = [
    [10, 21, 4, 23, 1],
    [6, 16, 8, 12, 20],
    [13, 24, 0, 17, 3],
    [5, 11, 19, 9, 22],
    [18, 2, 15, 7, 14],
];

/// For each count of black panel dots (0 to 25), the five rows of a game dot.
const PATTERNS: [[[u8; 5]; 5]; 26] = {
    let mut out = [[[255u8; 5]; 5]; 26];
    let mut n = 0;
    while n < 26 {
        let mut y = 0;
        while y < 5 {
            let mut x = 0;
            while x < 5 {
                if (DITHER[y][x] as usize) < n {
                    out[n][y][x] = 0;
                }
                x += 1;
            }
            y += 1;
        }
        n += 1;
    }
    out
};

/// How many of a game dot's 25 panel dots are black for a grey (white 255).
#[inline]
pub fn blacks(grey: u8) -> usize {
    ((255 - grey as usize) * 25 + 127) / 255
}

/// The smallest rectangle of game dots holding every difference between two pictures.
pub fn changed<T: PartialEq>(a: &[T], b: &[T]) -> Option<(usize, usize, usize, usize)> {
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

/// Paint game dots `(x, y, w, h)` of the picture `grey` (white 255) into the screen
/// `pixels` (`width` across) in black and white, and say which part of the screen that
/// was. Each game dot is five by five panel dots, its grey a fixed pattern of them: a game
/// dot looks the same wherever it is, and its edges stay sharp.
pub fn paint(
    pixels: &mut [u8],
    width: usize,
    grey: &[u8],
    area: (usize, usize, usize, usize),
) -> Rect {
    let (gx, gy, gw, gh) = area;
    let s = SCALE as usize;
    for y in gy..gy + gh {
        let dots = &grey[y * W + gx..y * W + gx + gw];
        let px = PICTURE.x as usize + gx * s;
        for sub in 0..s {
            let py = PICTURE.y as usize + y * s + sub;
            let row = &mut pixels[py * width + px..py * width + px + gw * s];
            for (out, g) in row.chunks_exact_mut(s).zip(dots) {
                out.copy_from_slice(&PATTERNS[blacks(*g)][sub % 5]);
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
        let mut grey = vec![255u8; W * H];
        let mut px = vec![7u8; 825 * 1200];
        let all = paint(&mut px, 825, &grey, (0, 0, W, H));
        assert_eq!(all, PICTURE);
        assert!(px[PICTURE.y as usize * 825 + PICTURE.x as usize..][..800]
            .iter()
            .all(|p| *p == 255));
        assert_eq!(px[(PICTURE.y as usize - 1) * 825 + 20], 7);

        // The four shades of the Game Boy: none, a third, two thirds and all of the dots.
        assert_eq!([255, 170, 85, 0].map(blacks), [0, 8, 17, 25]);
        // Every count from none to all is a different pattern, each adding one dot.
        for n in 0..25 {
            let dark = |n: usize| PATTERNS[n].iter().flatten().filter(|p| **p == 0).count();
            assert_eq!((dark(n), dark(n + 1)), (n, n + 1));
        }

        // Mid grey: half the dots black.
        let before = grey.clone();
        for y in 10..12 {
            for x in 30..33 {
                grey[y * W + x] = 128;
            }
        }
        let area = changed(&before, &grey).unwrap();
        assert_eq!(area, (30, 10, 3, 2));
        let r = paint(&mut px, 825, &grey, area);
        assert_eq!(r, Rect::new(12 + 150, 68 + 50, 15, 10));
        let mut black = 0;
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                let p = px[y as usize * 825 + x as usize];
                assert!(p == 0 || p == 255);
                black += (p == 0) as u32;
            }
        }
        assert_eq!(black, 12 * 6, "12 of 25 dots in each of 6 game dots");
        assert_eq!(changed(&grey, &grey), None);
        // A game dot is the same pattern wherever it is.
        let at = |gx: usize, gy: usize| -> Vec<u8> {
            (0..5)
                .flat_map(|sub| {
                    let o = (PICTURE.y as usize + gy * 5 + sub) * 825 + PICTURE.x as usize + gx * 5;
                    px[o..o + 5].to_vec()
                })
                .collect()
        };
        assert_eq!(at(30, 10), at(32, 11));
    }
}
