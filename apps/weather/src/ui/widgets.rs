//! Custom widgets: weather glyph, metric tile, the 24-hour chart and the 10-day rows.
//! Everything is static, high contrast and drawn from plain data.

use std::cell::RefCell;
use std::rc::Rc;

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx as WCx, TextAlign, Widget};
use rosie_app::rosie_ui::Rect;

use crate::icons::{Glyph, GlyphCache};
use crate::model::Hour;
use crate::time::fmt_hour_short;
use crate::units::{fmt_temp, TempUnit};

/// Glyph rasters are shared between all widgets of the app.
pub type Glyphs = Rc<RefCell<GlyphCache>>;

/// Draw one line of text vertically centred in `r` (room below for descenders).
fn text_mid(cx: &mut WCx, c: &mut Canvas, s: &str, st: &TextStyle, r: Rect, al: TextAlign) {
    let (_, h) = cx.text.measure(s, st, Some(r.w.max(1)), Some(1));
    let y = r.y + (r.h as i32 - h as i32) / 2;
    cx.text
        .draw(c, s, st, Rect::new(r.x, y, r.w, h + h / 4), al, Some(1));
}

/// A weather glyph of a fixed size.
pub struct GlyphView {
    pub glyphs: Glyphs,
    pub glyph: Glyph,
    pub size: u32,
    pub r: Rect,
}

pub fn glyph_view(glyphs: &Glyphs, glyph: Glyph, size: u32) -> GlyphView {
    GlyphView {
        glyphs: glyphs.clone(),
        glyph,
        size,
        r: Rect::new(0, 0, 0, 0),
    }
}

impl<M> Widget<M> for GlyphView {
    fn measure(&mut self, _: &mut WCx, _: u32, _: u32) -> (u32, u32) {
        (self.size, self.size)
    }
    fn layout(&mut self, _: &mut WCx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, _: &mut WCx, c: &mut Canvas) {
        let s = self.size.min(self.r.w).min(self.r.h);
        let r = Rect::new(
            self.r.x + (self.r.w - s) as i32 / 2,
            self.r.y + (self.r.h - s) as i32 / 2,
            s,
            s,
        );
        self.glyphs.borrow_mut().draw(c, self.glyph, r);
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

/// A small glyph with a value and a caption beside it.
pub struct MetricTile {
    pub glyphs: Glyphs,
    pub glyph: Glyph,
    pub value: String,
    pub caption: String,
    pub r: Rect,
}

pub const TILE_H: u32 = 62;
const VALUE: TextStyle = TextStyle::new(Family::Sans, 12.0, 600, 1.2);

impl<M> Widget<M> for MetricTile {
    fn measure(&mut self, _: &mut WCx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, TILE_H)
    }
    fn layout(&mut self, _: &mut WCx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut WCx, c: &mut Canvas) {
        let r = self.r;
        let g = Rect::new(r.x, r.y + (r.h as i32 - 40) / 2, 40, 40);
        self.glyphs.borrow_mut().draw(c, self.glyph, g);
        let tx = r.x + 52;
        let tw = (r.right() - tx).max(0) as u32;
        cx.text.draw(
            c,
            &self.value,
            &VALUE,
            Rect::new(tx, r.y + 2, tw, 34),
            TextAlign::Left,
            Some(1),
        );
        cx.text.draw(
            c,
            &self.caption,
            &CAPTION,
            Rect::new(tx, r.y + 34, tw, 28),
            TextAlign::Left,
            Some(1),
        );
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

/// What the bars under the temperature line show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bars {
    /// Chance of precipitation, 0..=100 %.
    Chance,
    /// Precipitation amount, scaled to `max` (in the display unit, labels preformatted).
    Amount { max_mm: f32 },
}

/// The next hours: glyphs every 3 h with hour and temperature labels, the temperature line
/// over every hour, and precipitation bars along the bottom.
pub struct HourChart {
    pub glyphs: Glyphs,
    pub hours: Vec<Hour>,
    pub unit: TempUnit,
    pub h24: bool,
    pub bars: Bars,
    /// Labels for the bar scale: top, middle, bottom.
    pub scale_labels: [String; 3],
    pub caption: String,
    pub r: Rect,
}

/// Slots in the chart.
pub const CHART_HOURS: usize = 24;
const GUTTER: i32 = 56;
const GLYPH_PX: u32 = 56;
const SMALL: TextStyle = TextStyle::new(Family::Sans, 8.5, 400, 1.2).color(INK_2);
const TEMP_LABEL: TextStyle = TextStyle::new(Family::Sans, 10.5, 600, 1.2);
const HOUR_LABEL: TextStyle = TextStyle::new(Family::Sans, 9.5, 500, 1.2).color(INK_2);

impl<M> Widget<M> for HourChart {
    fn measure(&mut self, _: &mut WCx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, max_h.min(380))
    }
    fn layout(&mut self, _: &mut WCx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut WCx, c: &mut Canvas) {
        let r = self.r;
        if self.hours.is_empty() || r.h < 200 {
            return;
        }
        let n = self.hours.len().min(CHART_HOURS);
        let hours = &self.hours[..n];
        let gx0 = r.x + GUTTER;
        let gx1 = r.right() - 8;
        let cw = (gx1 - gx0) as f32 / CHART_HOURS as f32;
        let xi = |i: usize| gx0 as f32 + (i as f32 + 0.5) * cw;

        // Vertical budget.
        let top_h = GLYPH_PX as i32 + 4 + 22 + 28; // glyphs, hour label, temp label
        let cap_h = 26;
        let free = r.h as i32 - top_h - cap_h - 12;
        let line_h = free * 58 / 100;
        let bars_h = free - line_h - 10;
        let line_top = r.y + top_h + 4;
        let bars_top = line_top + line_h + 10;
        let bars_bottom = bars_top + bars_h;

        // Light hour gridlines at the labelled hours, from the line area to the bar baseline.
        for i in (0..n).step_by(3) {
            let x = xi(i) as i32;
            c.fill_rect(
                Rect::new(x, line_top, 1, (bars_bottom - line_top) as u32),
                FILL,
            );
        }

        // Glyph row with hour and temperature labels every 3 hours.
        for i in (0..n).step_by(3) {
            let h = &self.hours[i];
            let cxp = xi(i) as i32;
            let g = Rect::new(cxp - GLYPH_PX as i32 / 2, r.y, GLYPH_PX, GLYPH_PX);
            self.glyphs
                .borrow_mut()
                .draw(c, crate::wmo::glyph(h.code, h.is_day), g);
            let lw = (cw * 3.0) as u32;
            let lx = cxp - lw as i32 / 2;
            text_mid(
                cx,
                c,
                &fmt_hour_short(h.time, self.h24),
                &HOUR_LABEL,
                Rect::new(lx, r.y + GLYPH_PX as i32 + 2, lw, 22),
                TextAlign::Center,
            );
            text_mid(
                cx,
                c,
                &fmt_temp(h.temp_c, self.unit),
                &TEMP_LABEL,
                Rect::new(lx, r.y + GLYPH_PX as i32 + 24, lw, 28),
                TextAlign::Center,
            );
        }

        // Temperature line.
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for h in hours {
            lo = lo.min(h.temp_c);
            hi = hi.max(h.temp_c);
        }
        if hi - lo < 2.0 {
            let mid = (hi + lo) / 2.0;
            lo = mid - 1.0;
            hi = mid + 1.0;
        }
        let pad = 34.0;
        let (py0, py1) = (line_top as f32 + pad, (line_top + line_h) as f32 - pad);
        let yt = |t: f32| py1 - (t - lo) / (hi - lo) * (py1 - py0);
        for i in 1..n {
            c.line(
                xi(i - 1),
                yt(hours[i - 1].temp_c),
                xi(i),
                yt(hours[i].temp_c),
                3.0,
                INK,
            );
        }
        // Extremes: a dot and the number (above the highest point, below the lowest).
        let imax = (0..n).fold(0, |b, i| {
            if hours[i].temp_c > hours[b].temp_c {
                i
            } else {
                b
            }
        });
        let imin = (0..n).fold(0, |b, i| {
            if hours[i].temp_c < hours[b].temp_c {
                i
            } else {
                b
            }
        });
        for (i, above) in [(imax, true), (imin, false)] {
            let (x, y) = (xi(i), yt(hours[i].temp_c));
            c.fill_circle(x, y, 5.0, INK);
            let ty = if above { y as i32 - 32 } else { y as i32 + 6 };
            let lx = (x as i32 - 40).clamp(r.x, r.right() - 80);
            let st = TEMP_LABEL.color(INK);
            cx.text.draw(
                c,
                &fmt_temp(hours[i].temp_c, self.unit),
                &st,
                Rect::new(lx, ty, 80, 30),
                TextAlign::Center,
                Some(1),
            );
        }

        // Precipitation bars with a 0 / 50 / 100 hint.
        let bh = bars_h.max(10) as f32;
        c.fill_rect(Rect::new(gx0, bars_bottom, (gx1 - gx0) as u32, 1), INK_3);
        for frac in [1.0f32, 0.5] {
            let y = bars_bottom - (bh * frac) as i32;
            for x in (gx0..gx1).step_by(8) {
                c.fill_rect(Rect::new(x, y, 4, 1), LINE);
            }
        }
        for (frac, s) in [
            (1.0f32, &self.scale_labels[0]),
            (0.5, &self.scale_labels[1]),
            (0.0, &self.scale_labels[2]),
        ] {
            let y = bars_bottom - (bh * frac) as i32;
            cx.text.draw(
                c,
                s,
                &SMALL,
                Rect::new(r.x, y - 10, GUTTER as u32 - 8, 22),
                TextAlign::Right,
                Some(1),
            );
        }
        let bw = (cw - 6.0).max(4.0) as u32;
        for (i, h) in hours.iter().enumerate() {
            let frac = match self.bars {
                Bars::Chance => f32::from(h.precip_prob.unwrap_or(0)) / 100.0,
                Bars::Amount { max_mm } => (h.precip_mm / max_mm.max(0.1)).min(1.0),
            };
            let height = (bh * frac).round() as u32;
            if height == 0 {
                continue;
            }
            let x = xi(i) as i32 - bw as i32 / 2;
            c.fill_rect(Rect::new(x, bars_bottom - height as i32, bw, height), LINE);
            c.fill_rect(
                Rect::new(x, bars_bottom - height as i32, bw, 3.min(height)),
                INK_2,
            );
        }
        cx.text.draw(
            c,
            &self.caption,
            &CAPTION,
            Rect::new(gx0, bars_bottom + 4, (gx1 - gx0) as u32, 26),
            TextAlign::Left,
            Some(1),
        );
    }
    fn rect(&self) -> Rect {
        self.r
    }
}

/// One day of the 10-day list.
pub struct DayRow {
    pub glyphs: Glyphs,
    pub weekday: String,
    pub date: String,
    pub today: bool,
    pub glyph: Glyph,
    pub prob: Option<u8>,
    pub lo_text: String,
    pub hi_text: String,
    pub lo_c: f32,
    pub hi_c: f32,
    /// Overall min and max over all days shown (the track).
    pub span: (f32, f32),
    pub r: Rect,
}

impl<M> Widget<M> for DayRow {
    fn measure(&mut self, _: &mut WCx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, 76.min(max_h))
    }
    fn layout(&mut self, _: &mut WCx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut WCx, c: &mut Canvas) {
        let r = self.r;
        let day_st = TextStyle::new(Family::Sans, 11.5, if self.today { 700 } else { 500 }, 1.2);
        cx.text.draw(
            c,
            &self.weekday,
            &day_st,
            Rect::new(r.x, r.y + (r.h as i32 - 56) / 2, 150, 32),
            TextAlign::Left,
            Some(1),
        );
        cx.text.draw(
            c,
            &self.date,
            &CAPTION,
            Rect::new(r.x, r.y + (r.h as i32 - 56) / 2 + 28, 150, 28),
            TextAlign::Left,
            Some(1),
        );
        let g = Rect::new(r.x + 150, r.y + (r.h as i32 - 56) / 2, 56, 56);
        self.glyphs.borrow_mut().draw(c, self.glyph, g);
        if let Some(p) = self.prob.filter(|&p| p > 0) {
            text_mid(
                cx,
                c,
                &format!("{p}%"),
                &LABEL,
                Rect::new(r.x + 218, r.y, 72, r.h),
                TextAlign::Left,
            );
        }
        // Min .. max bar on the shared track.
        let bx = r.x + 296;
        let num_w = 60;
        let (tx0, tx1) = ((bx + num_w + 8) as f32, (r.right() - num_w - 8) as f32);
        let (lo, hi) = self.span;
        let pos = |t: f32| tx0 + (t - lo) / (hi - lo).max(1.0) * (tx1 - tx0);
        let cy = r.y as f32 + r.h as f32 / 2.0;
        let track = Rect::new(tx0 as i32, cy as i32 - 5, (tx1 - tx0) as u32, 10);
        c.fill_rounded(track, 5.0, FILL);
        let (a, b) = (pos(self.lo_c), pos(self.hi_c).max(pos(self.lo_c) + 10.0));
        c.fill_rounded(
            Rect::new(a as i32, cy as i32 - 6, (b - a) as u32, 12),
            6.0,
            INK,
        );
        let num = TextStyle::new(Family::Sans, 12.0, 600, 1.2);
        text_mid(
            cx,
            c,
            &self.lo_text,
            &num,
            Rect::new(bx, r.y, num_w as u32, r.h),
            TextAlign::Right,
        );
        text_mid(
            cx,
            c,
            &self.hi_text,
            &num,
            Rect::new(r.right() - num_w, r.y, num_w as u32, r.h),
            TextAlign::Left,
        );
        c.fill_rect(Rect::new(r.x, r.bottom() - 1, r.w, 1), LINE);
    }
    fn rect(&self) -> Rect {
        self.r
    }
}
