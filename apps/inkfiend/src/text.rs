//! Letters in square dots, black or white only, so that what they are on can go to the
//! panel in its quickest mode (the same letters as Inkboy's).

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::Rect;

use tusche::{Font, Ink, Style};

/// Dots from one letter to the next; a letter is [`CAP`] dots high.
pub const ADVANCE: i32 = 6;
pub const CAP: i32 = 7;

/// Which of the font's letters `ch` is.
fn index(ch: char) -> usize {
    match ch {
        ' '..='~' => ch as usize - 32,
        '\u{d7}' => 95,
        '\u{b7}' => 96,
        '\u{25b6}' => 97,
        '\u{25c0}' => 98,
        _ => '?' as usize - 32,
    }
}

/// Tusche's font with this app's letters: bold is every dot doubled sideways.
const FONT: Font = Font::ink().without_thick().with_index(index);

pub fn width(s: &str, scale: i32) -> i32 {
    let n = s.chars().count() as i32;
    (n * ADVANCE - (n > 0) as i32) * scale
}

/// One line with its top left corner at (x, y); every dot of the letters `scale` panel
/// dots square, doubled sideways (bold). Drawn by Tusche's canvas, on this one's dots.
pub fn line(c: &mut Canvas, s: &str, x: i32, y: i32, scale: i32, grey: u8) {
    tusche_rosie::on(c, |t| {
        t.text(&FONT, s, x, y, Style::bold(scale), Ink::Grey(grey))
    });
}

/// A line in the middle of `r`.
pub fn mid(c: &mut Canvas, s: &str, r: Rect, scale: i32, grey: u8) {
    let x = r.x + (r.w as i32 - width(s, scale)) / 2;
    let y = r.y + (r.h as i32 - CAP * scale) / 2;
    line(c, s, x, y, scale, grey);
}

/// Text broken into lines of at most `cols` letters, at spaces where it can.
pub use tusche::text::wrap;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_keeps_every_word() {
        let w = wrap(
            "W_GetNumForName: PLAYPAL not found! and a_very_long_word_indeed",
            12,
        );
        assert!(w.iter().all(|l| l.chars().count() <= 12), "{w:?}");
        assert_eq!(
            w.concat().replace(' ', ""),
            "W_GetNumForName:PLAYPALnotfound!anda_very_long_word_indeed"
        );
    }
}
