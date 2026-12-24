//! Custom tiles for the month grid and the week list.

use super::marks::Mark;
use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx as WCx, TextAlign, Widget};
use rosie_app::rosie_ui::Rect;

/// One day in the month grid: day number, event dots, today/selected marks.
pub struct MonthTile<M> {
    pub day: u8,
    pub in_month: bool,
    pub today: bool,
    pub selected: bool,
    pub events: usize,
    /// Marks of the first events (at most three are drawn).
    pub marks: Vec<Mark>,
    pub on_tap: M,
    pub r: Rect,
}

impl<M: Clone> Widget<M> for MonthTile<M> {
    fn measure(&mut self, _: &mut WCx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w.min(106), 96)
    }
    fn layout(&mut self, _: &mut WCx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut WCx, c: &mut Canvas) {
        let r = Rect::new(
            self.r.x + 2,
            self.r.y + 2,
            self.r.w.saturating_sub(4),
            self.r.h.saturating_sub(4),
        );
        let fg = if self.today {
            PAPER
        } else if self.in_month {
            INK
        } else {
            INK_3
        };
        if self.today {
            c.fill_rounded(r, 10.0, INK);
        } else if self.selected {
            c.stroke_rounded(r, 10.0, 3.0, INK);
        } else {
            c.stroke_rounded(r, 10.0, 1.0, LINE);
        }
        let style = LABEL.color(fg);
        cx.text.draw(
            c,
            &self.day.to_string(),
            &style,
            Rect::new(r.x, r.y + 10, r.w, 30),
            TextAlign::Center,
            Some(1),
        );
        let cy = (r.bottom() - 22) as f32;
        let mid = r.x as f32 + r.w as f32 / 2.0;
        match self.events {
            0 => {}
            1..=3 => {
                let n = self.events as f32;
                let bg = if self.today { INK } else { PAPER };
                for i in 0..self.events {
                    let m = self.marks.get(i).copied().unwrap_or(Mark::Dot);
                    m.draw(
                        c,
                        mid + (i as f32 - (n - 1.0) / 2.0) * 18.0,
                        cy,
                        6.0,
                        fg,
                        bg,
                    );
                }
            }
            n => {
                let cap = CAPTION.color(if self.today { PAPER } else { INK });
                cx.text.draw(
                    c,
                    &format!("{n}"),
                    &cap,
                    Rect::new(r.x, r.bottom() - 36, r.w, 26),
                    TextAlign::Center,
                    Some(1),
                );
            }
        }
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        self.r.contains(x, y).then(|| (self.on_tap.clone(), self.r))
    }
}

/// One day in the week list: date block on the left, up to three lines of events.
pub struct WeekRow<M> {
    pub weekday: &'static str,
    pub day: u8,
    pub today: bool,
    pub selected: bool,
    /// Pre-formatted lines (already limited to what fits, last may be "+N more").
    pub lines: Vec<(Option<Mark>, String)>,
    pub on_tap: M,
    pub r: Rect,
}

impl<M: Clone> Widget<M> for WeekRow<M> {
    fn measure(&mut self, _: &mut WCx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, 112)
    }
    fn layout(&mut self, _: &mut WCx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut WCx, c: &mut Canvas) {
        let r = self.r;
        let block = Rect::new(r.x + 4, r.y + 6, 92, r.h.saturating_sub(14).min(96));
        let fg = if self.today { PAPER } else { INK };
        if self.today {
            c.fill_rounded(block, 12.0, INK);
        } else if self.selected {
            c.stroke_rounded(block, 12.0, 3.0, INK);
        }
        let wd = CAPTION.color(if self.today { PAPER } else { INK_2 });
        cx.text.draw(
            c,
            self.weekday,
            &wd,
            Rect::new(block.x, block.y + 8, block.w, 26),
            TextAlign::Center,
            Some(1),
        );
        let dn = TITLE.color(fg);
        cx.text.draw(
            c,
            &self.day.to_string(),
            &dn,
            Rect::new(block.x, block.y + 36, block.w, 40),
            TextAlign::Center,
            Some(1),
        );
        let tx = block.right() + 16;
        let tw = (r.right() - tx - 4).max(0) as u32;
        let mut y = r.y + 10;
        if self.lines.is_empty() {
            cx.text.draw(
                c,
                "Nothing planned",
                &BODY.color(INK_3),
                Rect::new(tx, y + 22, tw, 34),
                TextAlign::Left,
                Some(1),
            );
        }
        for (i, (mark, l)) in self.lines.iter().enumerate() {
            let st = if l.starts_with('+') && i > 0 {
                CAPTION
            } else {
                BODY
            };
            let (mut x, mut w) = (tx, tw);
            if let Some(m) = mark {
                m.draw(c, tx as f32 + 9.0, y as f32 + 17.0, 7.0, INK, PAPER);
                x += 26;
                w = w.saturating_sub(26);
            }
            cx.text
                .draw(c, l, &st, Rect::new(x, y, w, 34), TextAlign::Left, Some(1));
            y += 34;
        }
        c.fill_rect(Rect::new(r.x, r.bottom() - 1, r.w, 1), LINE);
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        self.r.contains(x, y).then(|| (self.on_tap.clone(), self.r))
    }
}
