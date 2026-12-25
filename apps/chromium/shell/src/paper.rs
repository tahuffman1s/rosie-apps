//! The page on the panel, drawn with [Tusche](tusche).
//!
//! Rosie's SDK draws everything around the page and knows nothing of the page itself: the
//! page is a hole in its screen ([`Paper::set_hole`]). What is in the hole is a [`Sheet`]:
//! what changed in the engine's picture goes out at once as black and white dots, in the
//! panel's direct mode where it has one, and once it stands still it is shown again in the
//! panel's sixteen greys. A page turns in the time of a key press and is read in full
//! quality.
//!
//! Two that draw on one panel must agree on what it holds. [`Through`] stands before the
//! display: the SDK's updates lose their part in the hole, an update that drives every dot
//! (after sleep, or now and then against shadows) takes the page along, and what the hole
//! leaves behind when it closes is drawn over.

use rosie_app::rosie_platform::{Display, DisplayCaps, Frame, Platform, Refresh, Waveform};
use rosie_app::rosie_ui::Rect;
use rosie_app::Ctx;
use std::cell::{Cell, RefCell};
use std::io;
use std::rc::Rc;
use std::time::Duration;
use tusche::present::{Flush, Options, Pass, Presenter, Rest};
use tusche::{Leave, Pace, Pattern, Surface, View};

/// A tile's side. The page is whole tiles: 33 of them across the panel's 825 dots.
pub const TILE: u32 = 25;

/// The panel as both sides know it.
pub struct Paper {
    size: (u32, u32),
    /// What the panel has, or is on its way to.
    pixels: RefCell<Vec<u8>>,
    hole: Cell<Option<Rect>>,
    /// The hole closed or moved: what was in it is still on the panel.
    left: Cell<bool>,
    /// The sheet is sending, not the SDK.
    sheet: Cell<bool>,
    /// The SDK drove every dot of the panel since the sheet last asked.
    whole: Cell<bool>,
}

impl Paper {
    pub fn new(w: u32, h: u32) -> Rc<Paper> {
        Rc::new(Paper {
            size: (w, h),
            pixels: RefCell::new(vec![255; (w * h) as usize]),
            hole: Cell::new(None),
            left: Cell::new(false),
            sheet: Cell::new(false),
            whole: Cell::new(false),
        })
    }

    pub fn hole(&self) -> Option<Rect> {
        self.hole.get()
    }

    /// Where the page is from now on. To be said before the SDK shows the view that has it.
    pub fn set_hole(&self, r: Option<Rect>) {
        if self.hole.get() != r {
            self.left.set(self.left.get() || self.hole.get().is_some());
            self.hole.set(r);
        }
    }

    /// `platform` with this paper before its display.
    pub fn before(self: &Rc<Self>, mut platform: Platform) -> Platform {
        platform.display = Box::new(Through {
            paper: self.clone(),
            inner: platform.display,
        });
        platform
    }
}

struct Through {
    paper: Rc<Paper>,
    inner: Box<dyn Display>,
}

impl Display for Through {
    fn size(&self) -> (u32, u32) {
        self.inner.size()
    }
    fn dpi(&self) -> u32 {
        self.inner.dpi()
    }
    fn present(&mut self, frame: &Frame, refresh: &[Refresh]) -> io::Result<()> {
        let p = &self.paper;
        if p.sheet.get() || (frame.width, frame.height) != p.size {
            return self.inner.present(frame, refresh);
        }
        let w = frame.width as usize;
        let hole = p.hole.get();
        let mut pixels = p.pixels.borrow_mut();
        for (y, (to, from)) in pixels
            .chunks_exact_mut(w)
            .zip(frame.pixels.chunks_exact(w))
            .enumerate()
        {
            match hole.filter(|h| (h.y..h.bottom()).contains(&(y as i32))) {
                Some(h) => {
                    to[..h.x as usize].copy_from_slice(&from[..h.x as usize]);
                    to[h.right() as usize..].copy_from_slice(&from[h.right() as usize..]);
                }
                None => to.copy_from_slice(from),
            }
        }
        let every = |r: &Refresh| r.full && r.rect == Rect::new(0, 0, frame.width, frame.height);
        let list = if let Some(r) = refresh.iter().find(|r| every(r)) {
            p.whole.set(true);
            vec![*r]
        } else if p.left.get() {
            // The SDK does not know what the page left: everything that differs, in greys.
            vec![Refresh {
                rect: Rect::new(0, 0, frame.width, frame.height),
                waveform: Waveform::Gl16,
                full: false,
            }]
        } else {
            refresh.iter().flat_map(|r| around(r, hole)).collect()
        };
        if !list.is_empty() {
            self.inner.present(
                &Frame {
                    pixels: &pixels,
                    ..*frame
                },
                &list,
            )?;
            p.left.set(false);
        }
        Ok(())
    }
    fn wait_idle(&mut self, timeout: Duration) -> io::Result<()> {
        self.inner.wait_idle(timeout)
    }
    fn caps(&mut self) -> DisplayCaps {
        self.inner.caps()
    }
    fn read_rect(&mut self, r: Rect, out: &mut [u8]) -> io::Result<bool> {
        self.inner.read_rect(r, out)
    }
    fn game_mode(&mut self, on: bool) {
        self.inner.game_mode(on);
    }
}

/// `r` without what of it is in `hole`.
fn around(r: &Refresh, hole: Option<Rect>) -> Vec<Refresh> {
    let a = r.rect;
    let i = hole.map(|h| a.intersect(&h)).unwrap_or_default();
    if i.is_empty() {
        return vec![*r];
    }
    let part = |x: i32, y: i32, right: i32, bottom: i32| Refresh {
        rect: Rect::new(x, y, (right - x).max(0) as u32, (bottom - y).max(0) as u32),
        ..*r
    };
    let mut v = vec![
        part(a.x, a.y, a.right(), i.y),
        part(a.x, i.bottom(), a.right(), a.bottom()),
        part(a.x, i.y, i.x, i.bottom()),
        part(i.right(), i.y, a.right(), i.bottom()),
    ];
    v.retain(|p| !p.rect.is_empty());
    v
}

/// A page is read, not played: a tile goes out again when the panel has shown it, and a
/// change of the whole page (a turn, a new page) as one picture.
const PACE: Pace = Pace {
    gap_ms: 125,
    big_percent: 25,
    settle_ms: Some(60),
    max_in_flight: 32,
    flight_ms: 300,
    backoff_ms: 80,
    backoff_most_ms: 640,
    max_rects: 6,
    leave: Leave::Together,
};

/// The page in its hole.
pub struct Sheet {
    paper: Rc<Paper>,
    at: Rect,
    /// The engine's picture, cut or filled up to the hole.
    grey: Vec<u8>,
    dots: Surface,
    show: Presenter,
    /// For the page at rest.
    greys: Pattern,
    changed: Vec<usize>,
    spot: Option<Rect>,
    fresh: bool,
    moving: bool,
}

impl Sheet {
    /// A sheet for the hole `at`, which is whole tiles.
    pub fn new(paper: &Rc<Paper>, at: Rect) -> Sheet {
        let (w, h) = (at.w as usize, at.h as usize);
        // Letters have soft edges: near black is black and near white is white, or every
        // letter would wear a fringe of dots until the page rests.
        let mut dots = Surface::new(
            View::scaled(w, h, 1, 1),
            TILE as usize,
            Pattern::bayer4().clamped(80, 208),
            1,
        );
        dots.set_greys(Surface::plain_greys());
        let rest = Rest {
            still_ms: 300,
            flash_wear: 12,
            grey_ms: 500,
            max_rects: 4,
            each_tile: true,
            foresee: None,
        };
        // A pale grey has the same dots as white. Its tiles go out too, though no dot of
        // them turns: only what went out quick is shown again in greys.
        let opts = Options {
            rest: Some(rest),
            skip_unchanged: false,
            ..Options::default()
        };
        Sheet {
            paper: paper.clone(),
            at,
            grey: vec![255; w * h],
            dots,
            show: Presenter::new(tusche::Rect::new(at.x, at.y, at.w, at.h), TILE, PACE, opts),
            greys: Pattern::bayer4(),
            changed: Vec::new(),
            spot: None,
            fresh: true,
            moving: false,
        }
    }

    pub fn at(&self) -> Rect {
        self.at
    }

    /// The engine's picture, `width` across. It may be a little larger or smaller than the
    /// hole: the engine counts in CSS pixels.
    pub fn picture(&mut self, pixels: &[u8], width: usize) {
        let w = self.at.w as usize;
        let mut rows = pixels.chunks_exact(width.max(1));
        for to in self.grey.chunks_exact_mut(w) {
            let n = rows.next().map_or(0, |from| {
                let n = w.min(from.len());
                to[..n].copy_from_slice(&from[..n]);
                n
            });
            to[n..].fill(255);
        }
    }

    /// The spot under a finger, turned dark: the page's own answer takes longer. `None`:
    /// the finger is gone.
    pub fn touch(&mut self, spot: Option<Rect>) {
        for r in [self.spot, spot].into_iter().flatten() {
            self.show.mark_rect(tusche::Rect::new(r.x, r.y, r.w, r.h));
        }
        self.spot = spot;
    }

    /// Send what is due. `true` as long as there is more to come.
    pub fn flush(&mut self, now_ms: u64, cx: &mut Ctx) -> bool {
        let (w, h) = self.paper.size;
        let paper = self.paper.clone();
        let mut pixels = paper.pixels.borrow_mut();
        if paper.whole.replace(false) || self.fresh {
            self.fresh = false;
            self.show.redrawn(&tusche::Frame {
                pixels: &pixels,
                width: w as usize,
                height: h as usize,
            });
        }
        self.dots.look(&self.grey, &mut self.changed);
        for &i in &self.changed {
            self.show.mark(i);
        }
        self.show.looked(self.changed.len());
        if !self.moving && !self.show.at_rest() {
            // Dots on their way may be turned round, and the panel stays awake.
            self.moving = true;
            cx.platform_mut().display.game_mode(true);
        }
        let quick = tusche_rosie::quickest(cx);
        let mut panel = tusche_rosie::Display::new(cx, quick);
        let (at, stride, spot) = (self.at, w as usize, self.spot);
        let (dots, greys, grey) = (&mut self.dots, &self.greys, &self.grey);
        paper.sheet.set(true);
        let done = self.show.flush(
            now_ms,
            &mut panel,
            &mut pixels,
            stride,
            |i, r, pass, pixels| {
                match pass {
                    Pass::Quick => {
                        dots.draw(i);
                        dots.blit(i, pixels, stride, (at.x as usize, at.y as usize));
                    }
                    Pass::Clean => {
                        for y in r.y as usize..r.bottom() as usize {
                            let line = (y - at.y as usize) * at.w as usize;
                            for x in r.x as usize..r.right() as usize {
                                pixels[y * stride + x] =
                                    greys.level(grey[line + x - at.x as usize], x, y, 16);
                            }
                        }
                    }
                }
                let dark = spot
                    .map(|s| s.intersect(&tusche_rosie::rect(r)))
                    .unwrap_or_default();
                for y in dark.y as usize..dark.bottom() as usize {
                    for p in &mut pixels
                        [y * stride + dark.x as usize..y * stride + dark.right() as usize]
                    {
                        *p = 255 - *p;
                    }
                }
            },
        );
        paper.sheet.set(false);
        let more = !self.show.at_rest() || !matches!(done, Flush::Idle | Flush::Unchanged);
        if self.moving && !more {
            self.still(cx);
        }
        more
    }

    /// Nothing moves, or something else is on the screen.
    pub fn still(&mut self, cx: &mut Ctx) {
        if std::mem::take(&mut self.moving) {
            cx.platform_mut().display.game_mode(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: u32, h: u32) -> Refresh {
        Refresh {
            rect: Rect::new(x, y, w, h),
            waveform: Waveform::Du,
            full: false,
        }
    }

    #[test]
    fn updates_go_around_the_hole() {
        let hole = Some(Rect::new(10, 10, 20, 20));
        assert_eq!(around(&r(0, 0, 40, 10), hole), [r(0, 0, 40, 10)]);
        assert_eq!(around(&r(12, 12, 5, 5), hole), []);
        let all = around(&r(0, 0, 40, 40), hole);
        assert_eq!(
            all,
            [
                r(0, 0, 40, 10),
                r(0, 30, 40, 10),
                r(0, 10, 10, 20),
                r(30, 10, 10, 20)
            ]
        );
        assert_eq!(around(&r(0, 0, 40, 40), None), [r(0, 0, 40, 40)]);
    }
}
