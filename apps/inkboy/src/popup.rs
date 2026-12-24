//! The box that pops up over the game when an achievement is earned: drawn into the game's
//! own picture, at its own size, as the game's text boxes are. It springs up from the
//! bottom (over, then back), stars twinkle round it, and it drops away again.

use rosie_app::rosie_ui::canvas::{Canvas, GreyImage};
use rosie_app::rosie_ui::Rect;

use crate::pixel;

/// How long a box shows, all in (ms).
pub const SHOW_MS: u64 = 4200;
/// One step of its movement (ms): a few, so the panel keeps up.
pub const STEP_MS: u64 = 90;

#[derive(Clone, Debug)]
pub struct Popup {
    /// The first line: "ACHIEVEMENT!", "GAME MASTERED!".
    pub head: String,
    pub title: String,
    /// The last line: "+10 POINTS".
    pub foot: String,
    pub badge: Option<GreyImage>,
}

/// A trophy, for an achievement without a picture.
const TROPHY: [&str; 12] = [
    "############",
    "#oooooooooo#",
    "##oooooooo##",
    "##oo#oo#oo##",
    " #oooooooo# ",
    "  #oooooo#  ",
    "   #oooo#   ",
    "    #oo#    ",
    "    #oo#    ",
    "   ######   ",
    "  #oooooo#  ",
    "  ########  ",
];

/// How far up the box is at `t` ms after it came: 0 (down out of sight) to 1, a little
/// over 1 on its way up (a spring).
fn rise(t: u64) -> f32 {
    // In steps, so it moves as the panel can show.
    let t = t / STEP_MS * STEP_MS;
    let up = [0.0, 0.45, 0.9, 1.12, 1.04, 1.0];
    let i = (t / STEP_MS) as usize;
    if t + 4 * STEP_MS >= SHOW_MS {
        let left = (SHOW_MS.saturating_sub(t) / STEP_MS) as usize;
        return [0.0, 0.3, 0.7, 1.0][left.min(3)];
    }
    up.get(i).copied().unwrap_or(1.0)
}

/// Whether the box is still to be drawn `t` ms after it came.
pub fn showing(t: u64) -> bool {
    t < SHOW_MS
}

/// A picture made `size` by `size`, each dot the average of what it covers.
fn small(img: &GreyImage, size: u32) -> Vec<u8> {
    let (w, h) = (img.width.max(1), img.height.max(1));
    let mut out = vec![255; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let (x0, x1) = (x * w / size, ((x + 1) * w / size).max(x * w / size + 1));
            let (y0, y1) = (y * h / size, ((y + 1) * h / size).max(y * h / size + 1));
            let (mut sum, mut n) = (0u32, 0u32);
            for yy in y0..y1.min(h) {
                for xx in x0..x1.min(w) {
                    sum += img.pixels[(yy * w + xx) as usize] as u32;
                    n += 1;
                }
            }
            out[(y * size + x) as usize] = (sum / n.max(1)) as u8;
        }
    }
    out
}

/// A four-pointed star, its middle at (x, y), lit (`on`) or small.
fn twinkle(c: &mut Canvas, x: i32, y: i32, on: bool) {
    let r = if on { 3 } else { 1 };
    c.fill_rect(Rect::new(x - r, y, (2 * r + 1) as u32, 1), 0);
    c.fill_rect(Rect::new(x, y - r, 1, (2 * r + 1) as u32), 0);
    if on {
        c.fill_rect(Rect::new(x - 1, y - 1, 3, 3), 0);
    }
}

/// The box over the game's picture (`w` by `h` greys), `t` ms after it came.
pub fn draw(grey: &mut [u8], (w, h): (usize, usize), p: &Popup, t: u64) {
    if !showing(t) {
        return;
    }
    let (wi, hi) = (w as i32, h as i32);
    let mut c = Canvas::new(w as u32, h as u32);
    c.pixels.copy_from_slice(grey);
    let badge = if hi >= 160 && wi >= 200 { 32 } else { 24 };
    let pad = 4;
    let tx = pad + 3 + badge + 5;
    let cols = ((wi - tx - pad - 4) / pixel::ADVANCE).max(4) as usize;
    let lines = pixel::wrap(&p.title, cols, 2);
    let bh = (6 + 9 + lines.len() as i32 * 9 + 9 + 8).max(badge + 12);
    let bw = wi - 2 * pad;
    let top = hi - pad - bh;
    let y = top + ((1.0 - rise(t)) * (bh + pad + 2) as f32) as i32;
    // The box: black, white, black, as the games' own.
    let r = Rect::new(pad, y, bw as u32, bh as u32);
    c.fill_rect(r, 0);
    c.fill_rect(Rect::new(pad + 1, y + 1, bw as u32 - 2, bh as u32 - 2), 255);
    c.fill_rect(Rect::new(pad + 2, y + 2, bw as u32 - 4, bh as u32 - 4), 0);
    c.fill_rect(Rect::new(pad + 3, y + 3, bw as u32 - 6, bh as u32 - 6), 255);
    // The picture, or a trophy.
    let (bx, by) = (pad + 5, y + (bh - badge) / 2);
    match &p.badge {
        Some(img) => {
            let dots = small(img, badge as u32);
            pixel::frame(
                &mut c,
                Rect::new(bx - 1, by - 1, badge as u32 + 2, badge as u32 + 2),
                1,
                0,
                255,
            );
            for (i, v) in dots.iter().enumerate() {
                c.fill_rect(
                    Rect::new(bx + (i as i32 % badge), by + (i as i32 / badge), 1, 1),
                    *v,
                );
            }
        }
        None => {
            let scale = badge / 12;
            pixel::sprite(
                &mut c,
                &TROPHY,
                bx + (badge - 12 * scale) / 2,
                by + (badge - 12 * scale) / 2,
                scale,
            );
        }
    }
    // The words.
    let mut ly = y + 6;
    pixel::text_of(&mut c, &p.head, tx, ly, 1, 0, true);
    ly += 11;
    for l in &lines {
        pixel::text_of(&mut c, l, tx, ly, 1, 0, false);
        ly += 9;
    }
    pixel::text_of(&mut c, &p.foot, tx, ly + 1, 1, 0, false);
    // Stars round it, lit in turn, once it is up.
    if rise(t) >= 1.0 {
        let step = (t / (2 * STEP_MS)) as i32;
        let spots = [
            (pad + 2, y - 4),
            (pad + bw - 3, y - 4),
            (pad + bw / 2, y - 6),
            (pad + bw / 4, y - 3),
            (pad + 3 * bw / 4, y - 5),
        ];
        for (i, (sx, sy)) in spots.iter().enumerate() {
            if *sy > 3 {
                twinkle(&mut c, *sx, *sy, (i as i32 + step) % 2 == 0);
            }
        }
    }
    grey.copy_from_slice(&c.pixels);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_springs_up_stays_and_goes() {
        assert_eq!(rise(0), 0.0);
        assert!(rise(3 * STEP_MS) > 1.0, "over, on its way up");
        assert_eq!(rise(2000), 1.0);
        assert!(rise(SHOW_MS - STEP_MS) < 1.0);
        assert!(!showing(SHOW_MS));
        let (w, h) = (160, 144);
        let mut grey = vec![128u8; w * h];
        let p = Popup {
            head: "ACHIEVEMENT!".into(),
            title: "First Light".into(),
            foot: "+5 POINTS".into(),
            badge: None,
        };
        draw(&mut grey, (w, h), &p, 2000);
        // Black and white where it is, the game above it as it was.
        assert_eq!(grey[10 * w + 80], 128);
        let bottom = &grey[(h - 10) * w..(h - 9) * w];
        assert!(bottom.contains(&0) && bottom.contains(&255));
    }
}
