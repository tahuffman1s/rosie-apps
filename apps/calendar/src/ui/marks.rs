//! Calendar identity in greyscale: a small distinct shape per calendar, ordered so that
//! neighbours in the list differ as much as possible (filled / open, round / square /
//! diamond, black / grey). Calendar 0 (Local) is the plain black dot the app always had.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx as WCx, Widget};
use rosie_app::rosie_ui::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Dot,
    Ring,
    Square,
    SquareRing,
    Diamond,
    DiamondRing,
    GreyDot,
    GreySquare,
}

pub const ORDER: [Mark; 8] = [
    Mark::Dot,
    Mark::Ring,
    Mark::Square,
    Mark::SquareRing,
    Mark::Diamond,
    Mark::DiamondRing,
    Mark::GreyDot,
    Mark::GreySquare,
];

/// The mark of calendar number `cal` (0 = Local, remote calendars 1..).
pub fn mark_for(cal: u32) -> Mark {
    ORDER[cal as usize % ORDER.len()]
}

impl Mark {
    /// Draw centred at (x, y) with half-size `r`. `ink` is the foreground grey, `paper`
    /// the background under it (the "hole" of open shapes and the base of grey ones).
    pub fn draw(self, c: &mut Canvas, x: f32, y: f32, r: f32, ink: u8, paper: u8) {
        let grey = ink / 2 + paper / 2;
        let ri = r.round() as i32;
        let (xi, yi) = (x.round() as i32, y.round() as i32);
        let sq = Rect::new(xi - ri, yi - ri, (2 * ri) as u32, (2 * ri) as u32);
        match self {
            Mark::Dot => c.fill_circle(x, y, r, ink),
            Mark::GreyDot => c.fill_circle(x, y, r, grey),
            Mark::Ring => c.stroke_circle(x, y, r - 1.0, 2.0, ink),
            Mark::Square => c.fill_rect(sq, ink),
            Mark::GreySquare => c.fill_rect(sq, grey),
            Mark::SquareRing => {
                c.fill_rect(sq, ink);
                c.fill_rect(
                    Rect::new(
                        sq.x + 2,
                        sq.y + 2,
                        sq.w.saturating_sub(4),
                        sq.h.saturating_sub(4),
                    ),
                    paper,
                );
            }
            Mark::Diamond | Mark::DiamondRing => {
                let rr = ri + 1;
                for dy in -rr..=rr {
                    let w = rr - dy.abs();
                    let row = Rect::new(xi - w, yi + dy, (2 * w + 1) as u32, 1);
                    c.fill_rect(row, ink);
                    if self == Mark::DiamondRing && w >= 3 {
                        let inner = Rect::new(xi - w + 2, yi + dy, (2 * w - 3) as u32, 1);
                        c.fill_rect(inner, paper);
                    }
                }
            }
        }
    }
}

/// A fixed-size widget showing one mark (list rows, labels).
pub struct MarkView {
    pub mark: Mark,
    pub size: u32,
    pub r: Rect,
}

pub fn mark_view(cal: u32) -> MarkView {
    MarkView {
        mark: mark_for(cal),
        size: 28,
        r: Rect::new(0, 0, 0, 0),
    }
}

impl<M> Widget<M> for MarkView {
    fn measure(&mut self, _: &mut WCx, _: u32, _: u32) -> (u32, u32) {
        (self.size, self.size)
    }
    fn layout(&mut self, _: &mut WCx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, _: &mut WCx, c: &mut Canvas) {
        let r = self.r;
        let h = self.size as f32 / 2.0 - 3.0;
        self.mark.draw(
            c,
            r.x as f32 + r.w as f32 / 2.0,
            r.y as f32 + r.h as f32 / 2.0,
            h,
            INK,
            PAPER,
        );
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_distinct_and_local_is_the_dot() {
        assert_eq!(mark_for(0), Mark::Dot);
        let mut seen = std::collections::HashSet::new();
        for i in 0..ORDER.len() as u32 {
            assert!(seen.insert(mark_for(i) as u8));
        }
        assert_eq!(mark_for(8), Mark::Dot);
    }

    #[test]
    fn open_marks_have_a_hole() {
        for (m, hole) in [
            (Mark::Ring, true),
            (Mark::SquareRing, true),
            (Mark::DiamondRing, true),
            (Mark::Dot, false),
            (Mark::Diamond, false),
        ] {
            let mut c = Canvas::new(40, 40);
            c.fill(PAPER);
            m.draw(&mut c, 20.0, 20.0, 10.0, INK, PAPER);
            let centre = c.frame().pixels[20 * 40 + 20];
            assert_eq!(centre != INK, hole, "{m:?}");
        }
    }
}
