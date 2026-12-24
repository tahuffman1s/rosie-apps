//! The widget that shows one page of an article, and the pictures it draws.

use std::cell::RefCell;
use std::rc::Rc;

use rosie_app::rosie_ui::canvas::{Canvas, GreyImage};
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::{Ctx as WCx, TextAlign, Widget};
use rosie_app::rosie_ui::Rect;

use super::page::{Layouter, Op, Typo};
use crate::doc::{target, Doc, Target};
use crate::zim::Zim;

/// Pictures decoded for the pages shown lately.
const KEPT: usize = 12;

/// The pictures of the article shown: read from the archive and decoded when first drawn.
pub struct Pictures {
    pub zim: Rc<Zim>,
    /// The content path of the article (picture addresses are relative to it).
    pub base: String,
    kept: RefCell<Vec<(String, u32, Option<Rc<GreyImage>>)>>,
}

impl Pictures {
    pub fn new(zim: Rc<Zim>, base: String) -> Pictures {
        Pictures {
            zim,
            base,
            kept: RefCell::new(Vec::new()),
        }
    }

    /// Whether the archive has the picture at this address.
    pub fn has(zim: &Zim, base: &str, src: &str) -> bool {
        matches!(target(base, src), Target::Page(p, _) if zim.lookup(&p).is_some())
    }

    fn get(&self, src: &str, w: u32, h: u32) -> Option<Rc<GreyImage>> {
        if let Some((_, _, img)) = self
            .kept
            .borrow()
            .iter()
            .find(|(s, kw, _)| s == src && *kw == w)
        {
            return img.clone();
        }
        let img = match target(&self.base, src) {
            Target::Page(p, _) => self
                .zim
                .lookup(&p)
                .and_then(|e| self.zim.resolve(e))
                .and_then(|e| self.zim.read(&e).ok())
                .and_then(|b| crate::picture::decode(&b, w, h))
                .map(Rc::new),
            _ => None,
        };
        let mut kept = self.kept.borrow_mut();
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push((src.to_string(), w, img.clone()));
        img
    }
}

/// The article being read, set for the page it is shown on. Shared between the app (which
/// turns pages and follows links) and the widget (which knows the page's size).
pub struct Reading {
    pub doc: Rc<Doc>,
    pub pictures: Pictures,
    pub laid: Option<Layouter>,
}

pub type Shared = Rc<RefCell<Reading>>;

impl Reading {
    /// The layout for this size and type; a new one when either changed.
    pub fn laid_for(&mut self, typo: Typo, w: u32, h: u32) -> &mut Layouter {
        let stale = self
            .laid
            .as_ref()
            .is_none_or(|l| (l.typo, l.w, l.h) != (typo, w, h));
        if stale {
            self.laid = Some(Layouter::new(self.doc.clone(), typo, w, h));
        }
        self.laid.as_mut().unwrap()
    }
}

/// Height of the page footer ("Page 2 of 7" between two arrows).
pub const FOOT_H: u32 = TARGET;

/// Draws one page with its footer. A tap on a link follows it; a tap elsewhere turns the page
/// (back in the left third, on otherwise).
pub struct PageView<M> {
    pub reading: Shared,
    pub typo: Typo,
    pub page: usize,
    pub prev: M,
    pub next: M,
    /// The message for a tap on link number n.
    pub link: fn(u32) -> M,
    pub r: Rect,
}

impl<M> PageView<M> {
    pub fn text_h(h: u32) -> u32 {
        h.saturating_sub(FOOT_H + S as u32)
    }
}

/// Draw the things of a page with its top left corner at (x, y).
pub fn draw_ops(cx: &mut WCx, c: &mut Canvas, ops: &[Op], pictures: &Pictures, x: i32, y: i32) {
    for op in ops {
        match op {
            Op::Fill { r, grey } => c.fill_rect(Rect::new(r.x + x, r.y + y, r.w, r.h), *grey),
            Op::Text {
                x: tx,
                y: ty,
                w,
                text,
                style,
            } => {
                let h = (style.px() * style.line_height).ceil() as u32;
                // Room to the right for the last glyph's overhang and below for descenders.
                cx.text.draw(
                    c,
                    text,
                    style,
                    Rect::new(tx + x, ty + y, w + 24, h + 8),
                    TextAlign::Left,
                    Some(1),
                );
            }
            Op::Image { r, src, .. } => {
                let at = Rect::new(r.x + x, r.y + y, r.w, r.h);
                match pictures.get(src, r.w, r.h) {
                    Some(img) => c.draw_image(&img, at),
                    None => c.fill_rect(at, FILL),
                }
            }
        }
    }
}

impl<M: Clone> Widget<M> for PageView<M> {
    fn measure(&mut self, _: &mut WCx, max_w: u32, max_h: u32) -> (u32, u32) {
        (max_w, max_h)
    }

    fn layout(&mut self, cx: &mut WCx, r: Rect) {
        self.r = r;
        let mut reading = self.reading.borrow_mut();
        reading
            .laid_for(self.typo, r.w, Self::text_h(r.h))
            .ensure_page(cx.text, self.page);
    }

    fn draw(&self, cx: &mut WCx, c: &mut Canvas) {
        let reading = self.reading.borrow();
        let Some(laid) = reading.laid.as_ref() else {
            return;
        };
        let n = laid.pages.len().max(1);
        let at = self.page.min(n - 1);
        let r = self.r;
        // Footer. The page count is only known when the whole article is set.
        let fy = r.bottom() - FOOT_H as i32;
        let label = if laid.done {
            format!("Page {} of {n}", at + 1)
        } else {
            format!("Page {}", at + 1)
        };
        let st = LABEL.color(INK_2);
        let (_, lh) = cx.text.measure(&label, &st, Some(r.w), Some(1));
        cx.text.draw(
            c,
            &label,
            &st,
            Rect::new(r.x, fy + (FOOT_H as i32 - lh as i32) / 2, r.w, lh + lh / 4),
            TextAlign::Center,
            Some(1),
        );
        let arrow = |x: i32| Rect::new(x, fy + (FOOT_H as i32 - ICON as i32) / 2, ICON, ICON);
        let grey = |on: bool| if on { INK } else { LINE };
        rosie_app::icons::draw(c, rosie_app::Icon::Back, arrow(r.x), grey(at > 0));
        rosie_app::icons::draw(
            c,
            rosie_app::Icon::Forward,
            arrow(r.right() - ICON as i32),
            grey(at + 1 < n),
        );
        if let Some(page) = laid.pages.get(at) {
            let saved = c.get_clip();
            c.clip(Some(Rect::new(r.x, r.y, r.w, Self::text_h(r.h) + S as u32)));
            draw_ops(cx, c, &page.ops, &reading.pictures, r.x, r.y);
            c.clip(saved);
        }
    }

    fn rect(&self) -> Rect {
        self.r
    }

    fn tap(&self, x: i32, y: i32) -> Option<(M, Rect)> {
        if !self.r.contains(x, y) {
            return None;
        }
        let reading = self.reading.borrow();
        if let Some((l, at)) = reading
            .laid
            .as_ref()
            .and_then(|laid| laid.link_at(self.page, x - self.r.x, y - self.r.y))
        {
            // The link's words are shown pressed at once.
            return Some((
                (self.link)(l),
                Rect::new(at.x + self.r.x - 2, at.y + self.r.y, at.w + 4, at.h),
            ));
        }
        let m = if x < self.r.x + self.r.w as i32 / 3 {
            self.prev.clone()
        } else {
            self.next.clone()
        };
        // An empty rect: nothing is inverted.
        Some((m, Rect::new(x, y, 0, 0)))
    }
}
