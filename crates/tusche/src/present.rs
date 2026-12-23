//! A picture kept on the panel: the loop every moving program runs.
//!
//! A [`Presenter`] joins the other parts. It is told which tiles of the picture changed,
//! and at every [`flush`](Presenter::flush) it asks its [`Sender`] what is due, has those
//! tiles drawn, gathers them into rectangles, gives them to the [`Panel`], and deals with
//! the answer:
//!
//! - **A tile that is as the panel has it is not sent.** The presenter keeps what the
//!   panel was last given. A tile that changed and changed back before it was due, or
//!   whose greys moved without a dot turning, costs nothing.
//! - **What the panel refuses is owed.** When the panel is full the tiles are sent again
//!   after the sender's pause, as one picture.
//! - **Tiles that leave the greys** go in the mode that drives from greys
//!   ([`Mode::Mono`]), the rest in the quickest ([`Mode::Quick`]).
//! - **When the picture has come to rest** (with [`Options::rest`]) what was shown quick
//!   is shown once more in the panel's greys, which takes the quick mode's shadows away;
//!   the program may draw those tiles again in real greys for it ([`Pass::Clean`]).
//!
//! ```
//! use tusche::{present::{Options, Pass, Presenter}, Pace, Recorder, Rect, Canvas, Ink};
//! let mut canvas = Canvas::new(400, 300);
//! canvas.set_tiles(Rect::new(0, 0, 400, 300), 20);
//! let mut panel = Recorder::default();
//! let mut show = Presenter::new(Rect::new(0, 0, 400, 300), 20, Pace::default(), Options::default());
//!
//! // At every look: draw, then send what is due.
//! canvas.disc(100, 100, 30, Ink::White);
//! show.flush_canvas(0, &mut panel, &mut canvas);
//! assert_eq!(panel.calls.len(), 1);
//! // The same picture again: nothing to send.
//! canvas.disc(100, 100, 30, Ink::White);
//! show.flush_canvas(40, &mut panel, &mut canvas);
//! assert_eq!(panel.calls.len(), 1);
//! ```

use crate::canvas::Canvas;
use crate::pace::{Pace, Sender};
use crate::panel::{Frame, Mode, Panel, Rect, Update};
use crate::tiles::{self, Cells, Grid, Join};

/// What a tile is drawn for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// To go out in a quick mode: black and white.
    Quick,
    /// The picture stands still and the tile goes out in the panel's greys: it may be
    /// drawn in real greys now, or left as it is.
    Clean,
}

/// Showing once more, in greys, what was shown quick, when the picture stands still.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rest {
    /// How long no tile must have changed (ms).
    pub still_ms: u64,
    /// Quick updates of a tile after which its clean-up is a flash ([`Mode::Flash`]),
    /// which takes away the shadows the grey mode leaves. 0: never.
    pub flash_wear: u16,
    /// How long the panel is busy with a grey update (ms).
    pub grey_ms: u64,
    /// The most rectangles a clean-up is sent as.
    pub max_rects: usize,
}

impl Default for Rest {
    fn default() -> Rest {
        Rest {
            still_ms: 1000,
            flash_wear: 0,
            grey_ms: 900,
            max_rects: 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// How changed tiles are gathered into rectangles.
    pub join: Join,
    /// A tile that is as the panel has it is not sent. Without it every tile that is due
    /// goes out, changed or not (the panel drives only the dots that changed).
    pub skip_unchanged: bool,
    /// After the panel was full, all that waited goes as one rectangle.
    pub whole_after_full: bool,
    pub rest: Option<Rest>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            join: Join::Runs,
            skip_unchanged: true,
            whole_after_full: false,
            rest: None,
        }
    }
}

/// What a flush did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flush {
    /// Nothing was due.
    Idle,
    /// Tiles were due, and all were as the panel has them.
    Unchanged,
    /// These went to the panel in quick modes.
    Sent { tiles: usize, updates: usize },
    /// These went in the panel's greys: the picture is at rest.
    Rested {
        tiles: usize,
        updates: usize,
        flash: bool,
    },
    /// The panel took no more; what was due is owed.
    Full,
}

/// What has gone to the panel since the presenter was made (or the counts were taken).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Calls the panel took, and the rectangles in them.
    pub presents: u64,
    pub updates: u64,
    /// Tiles sent, and tiles that were due but as the panel had them.
    pub tiles: u64,
    pub skipped: u64,
    /// Dots that were sent other than the panel had them: what the panel had to turn.
    pub dots: u64,
    /// Calls the panel refused.
    pub refused: u64,
    /// Clean-ups at rest.
    pub rests: u64,
}

pub struct Presenter {
    sender: Sender,
    area: Rect,
    tile: usize,
    grid: Grid,
    opts: Options,
    /// The picture's area as the panel was last given it.
    shown: Vec<u8>,
    /// Tiles shown quick since they were last shown in greys, and how often.
    rough: Vec<bool>,
    wear: Vec<u16>,
    /// A tile was marked since the last flush; when one last was (ms).
    moved: bool,
    changed_ms: u64,
    /// The panel refused a clean-up: not again before this (ms).
    rest_after: u64,
    stats: Stats,
}

impl Presenter {
    /// A presenter for the picture in `area` of the screen, cut into tiles of `tile` by
    /// `tile` dots (the area is cut to whole tiles). The panel is taken to show the
    /// picture already, in greys, all black: say otherwise with
    /// [`redrawn`](Self::redrawn).
    pub fn new(area: Rect, tile: u32, pace: Pace, opts: Options) -> Presenter {
        let tile = tile.max(1) as usize;
        let grid = Grid::new(area.w as usize / tile, area.h as usize / tile);
        let area = Rect::new(
            area.x,
            area.y,
            (grid.cols * tile) as u32,
            (grid.rows * tile) as u32,
        );
        Presenter {
            sender: Sender::new(grid, pace),
            area,
            tile,
            grid,
            opts,
            shown: vec![0; area.w as usize * area.h as usize],
            rough: vec![false; grid.len()],
            wear: vec![0; grid.len()],
            moved: false,
            changed_ms: 0,
            rest_after: 0,
            stats: Stats::default(),
        }
    }

    pub fn grid(&self) -> Grid {
        self.grid
    }

    /// The picture's area on the screen: whole tiles.
    pub fn area(&self) -> Rect {
        self.area
    }

    /// Where tile `i` is on the screen.
    pub fn tile_rect(&self, i: usize) -> Rect {
        self.cells_rect(&Cells::one(i, self.grid))
    }

    fn cells_rect(&self, c: &Cells) -> Rect {
        let t = self.tile;
        Rect::new(
            self.area.x + (c.col * t) as i32,
            self.area.y + (c.row * t) as i32,
            (c.cols * t) as u32,
            (c.rows * t) as u32,
        )
    }

    /// The sender, for its pace and what waits.
    pub fn sender(&mut self) -> &mut Sender {
        &mut self.sender
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// The counts so far, which start again from nothing.
    pub fn take_stats(&mut self) -> Stats {
        std::mem::take(&mut self.stats)
    }

    /// Tile `i` of the picture changed.
    pub fn mark(&mut self, i: usize) {
        self.sender.mark(i);
        self.moved = true;
    }

    /// The picture changed somewhere in `r` (of the screen).
    pub fn mark_rect(&mut self, r: Rect) {
        let r = r.intersect(&self.area);
        if r.is_empty() {
            return;
        }
        let t = self.tile as i32;
        for row in (r.y - self.area.y) / t..=(r.bottom() - 1 - self.area.y) / t {
            for col in (r.x - self.area.x) / t..=(r.right() - 1 - self.area.x) / t {
                self.mark(row as usize * self.grid.cols + col as usize);
            }
        }
    }

    /// A look at the picture found `changes` tiles changed (for [`Pace::settle_ms`]).
    pub fn looked(&mut self, changes: usize) {
        self.sender.looked(changes);
    }

    /// Nothing waits to go to the panel (a clean-up at rest may still come).
    pub fn at_rest(&self) -> bool {
        self.sender.at_rest()
    }

    /// The whole screen went to the panel by other means, in greys (a full redraw):
    /// `frame` is what the panel has now.
    pub fn redrawn(&mut self, frame: &Frame) {
        self.sender.redrawn();
        self.rough.fill(false);
        self.wear.fill(0);
        self.moved = false;
        let (w, a) = (self.area.w as usize, self.area);
        for row in 0..a.h as usize {
            let o = (a.y as usize + row) * frame.width + a.x as usize;
            self.shown[row * w..(row + 1) * w].copy_from_slice(&frame.pixels[o..o + w]);
        }
    }

    /// As [`redrawn`](Self::redrawn), for a screen that went out in black and white: no
    /// tile has greys to leave.
    pub fn redrawn_quick(&mut self, frame: &Frame) {
        self.redrawn(frame);
        self.sender.settled();
    }

    /// Whether tile `i` of the screen is other than the panel has it; how many dots.
    fn differs(&self, i: usize, pixels: &[u8], stride: usize) -> usize {
        let (t, w) = (self.tile, self.area.w as usize);
        let (x, y) = (i % self.grid.cols * t, i / self.grid.cols * t);
        let mut dots = 0;
        for row in y..y + t {
            let o = (self.area.y as usize + row) * stride + self.area.x as usize + x;
            let (new, old) = (&pixels[o..o + t], &self.shown[row * w + x..row * w + x + t]);
            if new != old {
                dots += new.iter().zip(old).filter(|(a, b)| a != b).count();
            }
        }
        dots
    }

    /// The panel has tile `i` as the screen has it.
    fn keep(&mut self, i: usize, pixels: &[u8], stride: usize) {
        let (t, w) = (self.tile, self.area.w as usize);
        let (x, y) = (i % self.grid.cols * t, i / self.grid.cols * t);
        for row in y..y + t {
            let o = (self.area.y as usize + row) * stride + self.area.x as usize + x;
            self.shown[row * w + x..row * w + x + t].copy_from_slice(&pixels[o..o + t]);
        }
    }

    /// Send what is due at `now_ms`. `pixels` is the whole screen (`stride` across);
    /// `draw` is asked to draw each tile that is due into it (tile, where it is on the
    /// screen, what for, the screen) and may do nothing when the screen is drawn already.
    pub fn flush<P: Panel>(
        &mut self,
        now_ms: u64,
        panel: &mut P,
        pixels: &mut [u8],
        stride: usize,
        mut draw: impl FnMut(usize, Rect, Pass, &mut [u8]),
    ) -> Flush {
        if std::mem::take(&mut self.moved) {
            self.changed_ms = now_ms;
        }
        let Some(out) = self.sender.step(now_ms) else {
            return self.rest(now_ms, panel, pixels, stride, draw);
        };
        let mut updates: Vec<Update> = Vec::new();
        let mut sent: Vec<usize> = Vec::new();
        let mut dots = 0;
        let mut most = None;
        // Those that leave the greys first: the quickest mode would count their dots as
        // shown without driving them.
        for (part, mode) in [(&out.leave, Mode::Mono), (&out.tiles, Mode::Quick)] {
            let mut new = Vec::with_capacity(part.len());
            for &i in part {
                draw(i, self.tile_rect(i), Pass::Quick, pixels);
                let turned = self.differs(i, pixels, stride);
                if turned > 0 || !self.opts.skip_unchanged {
                    dots += turned;
                    new.push(i);
                } else {
                    self.stats.skipped += 1;
                }
            }
            if new.is_empty() {
                continue;
            }
            let most = *most.get_or_insert_with(|| {
                if out.recovered && self.opts.whole_after_full {
                    1
                } else {
                    self.sender.most_rects(now_ms)
                }
            });
            let cells = tiles::rects(&new, self.grid, most, self.opts.join);
            updates.extend(cells.iter().map(|c| Update {
                rect: self.cells_rect(c),
                mode,
            }));
            sent.append(&mut new);
        }
        if sent.is_empty() {
            return Flush::Unchanged;
        }
        let height = pixels.len() / stride.max(1);
        if panel
            .present(
                &Frame {
                    pixels,
                    width: stride,
                    height,
                },
                &updates,
            )
            .is_err()
        {
            self.stats.refused += 1;
            self.sender.not_sent(&sent, now_ms);
            return Flush::Full;
        }
        self.sender.flying(updates.len(), now_ms);
        for &i in &sent {
            self.keep(i, pixels, stride);
            self.rough[i] = true;
            self.wear[i] = self.wear[i].saturating_add(1);
        }
        self.stats.presents += 1;
        self.stats.updates += updates.len() as u64;
        self.stats.tiles += sent.len() as u64;
        self.stats.dots += dots as u64;
        Flush::Sent {
            tiles: sent.len(),
            updates: updates.len(),
        }
    }

    /// The picture stands still: what was shown quick, once more in greys.
    fn rest<P: Panel>(
        &mut self,
        now_ms: u64,
        panel: &mut P,
        pixels: &mut [u8],
        stride: usize,
        mut draw: impl FnMut(usize, Rect, Pass, &mut [u8]),
    ) -> Flush {
        let Some(rest) = self.opts.rest else {
            return Flush::Idle;
        };
        let still = self.sender.at_rest()
            && now_ms.saturating_sub(self.changed_ms) >= rest.still_ms
            && now_ms >= self.rest_after;
        if !still || !self.rough.contains(&true) || self.sender.room(now_ms) < rest.max_rects.max(1)
        {
            return Flush::Idle;
        }
        let tiles: Vec<usize> = (0..self.grid.len()).filter(|i| self.rough[*i]).collect();
        let flash = rest.flash_wear > 0 && tiles.iter().any(|&i| self.wear[i] >= rest.flash_wear);
        for &i in &tiles {
            draw(i, self.tile_rect(i), Pass::Clean, pixels);
        }
        // Nothing moves: the rectangles may take in tiles that are clean already.
        let cells = tiles::rects(&tiles, self.grid, rest.max_rects, Join::Runs);
        let mode = if flash { Mode::Flash } else { Mode::Grey };
        let updates: Vec<Update> = cells
            .iter()
            .map(|c| Update {
                rect: self.cells_rect(c),
                mode,
            })
            .collect();
        let height = pixels.len() / stride.max(1);
        if panel
            .present(
                &Frame {
                    pixels,
                    width: stride,
                    height,
                },
                &updates,
            )
            .is_err()
        {
            // Later: the picture stays as it is meanwhile.
            self.stats.refused += 1;
            self.rest_after = now_ms + self.sender.pace().backoff_most_ms;
            return Flush::Full;
        }
        self.sender.flying_for(updates.len(), now_ms, rest.grey_ms);
        self.sender.freshen(&tiles);
        for &i in &tiles {
            self.keep(i, pixels, stride);
            self.rough[i] = false;
            if flash {
                self.wear[i] = 0;
            }
        }
        self.stats.presents += 1;
        self.stats.updates += updates.len() as u64;
        self.stats.rests += 1;
        Flush::Rested {
            tiles: tiles.len(),
            updates: updates.len(),
            flash,
        }
    }

    /// Send what is due of a canvas whose tiles are this presenter's
    /// ([`Canvas::set_tiles`] with the same area and tile): the tiles it was drawn in
    /// since the last flush are marked first. What was drawn outside the tiles is left
    /// to the program (see [`Canvas::take_damage`]) and returned.
    pub fn flush_canvas<P: Panel>(
        &mut self,
        now_ms: u64,
        panel: &mut P,
        canvas: &mut Canvas,
    ) -> (Flush, Option<Rect>) {
        assert_eq!(
            canvas.grid(),
            self.grid,
            "the canvas's tiles are not the presenter's"
        );
        let mut tiles = Vec::new();
        let stray = canvas.take_damage(&mut tiles);
        tiles.iter().for_each(|&i| self.mark(i));
        self.looked(tiles.len());
        let stride = canvas.width();
        (
            self.flush(now_ms, panel, canvas.pixels_mut(), stride, |_, _, _, _| {}),
            stray,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pace::Leave;
    use crate::panel::Recorder;
    use crate::Ink;

    const AREA: Rect = Rect::new(20, 10, 160, 100);

    fn pace() -> Pace {
        Pace {
            gap_ms: 120,
            max_in_flight: 32,
            flight_ms: 300,
            leave: Leave::Together,
            ..Pace::default()
        }
    }

    /// A white canvas the panel has, in black and white, and its presenter.
    fn shown(opts: Options) -> (Canvas, Presenter, Recorder) {
        let mut c = Canvas::new(200, 120);
        c.set_tiles(AREA, 20);
        c.fill(Ink::White);
        c.take_damage(&mut Vec::new());
        let mut p = Presenter::new(AREA, 20, pace(), opts);
        p.redrawn_quick(&c.frame());
        (c, p, Recorder::default())
    }

    #[test]
    fn what_was_drawn_goes_out_once_in_rectangles_of_whole_tiles() {
        let (mut c, mut p, mut panel) = shown(Options::default());
        assert_eq!(
            (p.grid(), p.area(), p.tile_rect(9)),
            (Grid::new(8, 5), AREA, Rect::new(40, 30, 20, 20))
        );
        c.rect(Rect::new(45, 35, 30, 10), Ink::Black);
        assert_eq!(
            p.flush_canvas(0, &mut panel, &mut c).0,
            Flush::Sent {
                tiles: 2,
                updates: 1
            }
        );
        assert_eq!(
            panel.calls,
            vec![vec![Update {
                rect: Rect::new(40, 30, 40, 20),
                mode: Mode::Quick
            }]]
        );
        assert_eq!(panel.screen, c.pixels());
        assert_eq!(p.flush_canvas(40, &mut panel, &mut c).0, Flush::Idle);
        let s = p.stats();
        assert_eq!(
            (s.presents, s.updates, s.tiles, s.dots, s.skipped),
            (1, 1, 2, 300, 0)
        );
    }

    #[test]
    fn a_tile_that_is_as_the_panel_has_it_is_not_sent() {
        let (mut c, mut p, mut panel) = shown(Options::default());
        // Drawn and wiped again before it was sent: the tiles were damaged, nothing turned.
        c.rect(Rect::new(45, 35, 30, 10), Ink::Black);
        c.rect(Rect::new(45, 35, 30, 10), Ink::White);
        assert_eq!(p.flush_canvas(0, &mut panel, &mut c).0, Flush::Unchanged);
        assert!(panel.calls.is_empty());
        assert_eq!(p.stats().skipped, 2);
        // Asked to send whatever is due: they go.
        let (mut c, mut p, mut panel) = shown(Options {
            skip_unchanged: false,
            ..Options::default()
        });
        c.rect(Rect::new(45, 35, 30, 10), Ink::Black);
        c.rect(Rect::new(45, 35, 30, 10), Ink::White);
        assert_eq!(
            p.flush_canvas(0, &mut panel, &mut c).0,
            Flush::Sent {
                tiles: 2,
                updates: 1
            }
        );
    }

    #[test]
    fn what_the_panel_refuses_is_sent_again_after_a_pause() {
        let (mut c, mut p, mut panel) = shown(Options {
            whole_after_full: true,
            ..Options::default()
        });
        c.rect(Rect::new(25, 15, 5, 5), Ink::Black);
        c.rect(Rect::new(165, 95, 5, 5), Ink::Black);
        panel.full = true;
        assert_eq!(p.flush_canvas(0, &mut panel, &mut c).0, Flush::Full);
        assert_eq!(
            p.flush_canvas(40, &mut panel, &mut c).0,
            Flush::Idle,
            "a pause first"
        );
        assert_eq!((panel.refused, p.stats().refused), (1, 1));
        panel.full = false;
        // All that waited as one rectangle, though the two tiles are far apart.
        assert_eq!(
            p.flush_canvas(120, &mut panel, &mut c).0,
            Flush::Sent {
                tiles: 2,
                updates: 1
            }
        );
        assert_eq!(panel.calls[0][0].rect, AREA);
        assert_eq!(panel.screen, c.pixels());
    }

    #[test]
    fn tiles_shown_in_greys_leave_them_in_the_mode_that_drives_from_greys() {
        let (mut c, mut p, mut panel) = shown(Options::default());
        p.redrawn(&c.frame());
        c.dot(25, 15, Ink::Black);
        p.flush_canvas(0, &mut panel, &mut c);
        c.dot(26, 15, Ink::Black);
        c.dot(165, 95, Ink::Black);
        p.flush_canvas(200, &mut panel, &mut c);
        let modes: Vec<Vec<Mode>> = panel
            .calls
            .iter()
            .map(|c| c.iter().map(|u| u.mode).collect())
            .collect();
        assert_eq!(modes, vec![vec![Mode::Mono], vec![Mode::Mono, Mode::Quick]]);
        assert_eq!(
            panel.calls[1][0].rect,
            Rect::new(160, 90, 20, 20),
            "the one that leaves the greys first"
        );
    }

    #[test]
    fn the_picture_at_rest_is_shown_once_more_in_greys() {
        let rest = Rest {
            still_ms: 500,
            flash_wear: 3,
            ..Rest::default()
        };
        let (mut c, mut p, mut panel) = shown(Options {
            rest: Some(rest),
            ..Options::default()
        });
        c.dot(25, 15, Ink::Black);
        p.flush_canvas(0, &mut panel, &mut c);
        assert_eq!(
            p.flush_canvas(400, &mut panel, &mut c).0,
            Flush::Idle,
            "not still long enough"
        );
        // The program may draw the tile in real greys for it.
        let stride = c.width();
        let mut asked = Vec::new();
        let done = p.flush(500, &mut panel, c.pixels_mut(), stride, |i, r, pass, px| {
            asked.push((i, r, pass));
            px[15 * stride + 27] = 0x88;
        });
        assert_eq!(
            done,
            Flush::Rested {
                tiles: 1,
                updates: 1,
                flash: false
            }
        );
        assert_eq!(asked, vec![(0, Rect::new(20, 10, 20, 20), Pass::Clean)]);
        assert_eq!(
            panel.calls[1],
            vec![Update {
                rect: Rect::new(20, 10, 20, 20),
                mode: Mode::Grey
            }]
        );
        assert_eq!(panel.screen[15 * 200 + 27], 0x88);
        assert_eq!(
            p.flush_canvas(2000, &mut panel, &mut c).0,
            Flush::Idle,
            "once"
        );
        // It is in greys now: its next change leaves them. Worn by three quick updates,
        // its clean-up is a flash.
        for k in 0..3 {
            c.dot(30 + k, 15, Ink::Black);
            p.flush_canvas(3000 + k as u64 * 200, &mut panel, &mut c);
        }
        assert_eq!(panel.calls[2][0].mode, Mode::Mono);
        assert_eq!(panel.calls[3][0].mode, Mode::Quick);
        assert_eq!(
            p.flush_canvas(5000, &mut panel, &mut c).0,
            Flush::Rested {
                tiles: 1,
                updates: 1,
                flash: true
            }
        );
        assert_eq!(panel.calls.last().unwrap()[0].mode, Mode::Flash);
        // A panel that is full then: again later, and nothing is lost.
        c.dot(40, 15, Ink::Black);
        p.flush_canvas(6000, &mut panel, &mut c);
        panel.full = true;
        assert_eq!(p.flush_canvas(7000, &mut panel, &mut c).0, Flush::Full);
        panel.full = false;
        assert_eq!(p.flush_canvas(7100, &mut panel, &mut c).0, Flush::Idle);
        assert!(matches!(
            p.flush_canvas(8000, &mut panel, &mut c).0,
            Flush::Rested { .. }
        ));
    }

    #[test]
    fn a_rectangle_marks_the_tiles_it_touches() {
        let (mut c, mut p, mut panel) = shown(Options {
            skip_unchanged: false,
            ..Options::default()
        });
        p.mark_rect(Rect::new(0, 0, 45, 35));
        p.mark_rect(Rect::new(500, 500, 10, 10));
        let stride = c.width();
        let done = p.flush(0, &mut panel, c.pixels_mut(), stride, |_, _, _, _| {});
        assert_eq!(
            done,
            Flush::Sent {
                tiles: 4,
                updates: 1
            }
        );
        assert_eq!(panel.calls[0][0].rect, Rect::new(20, 10, 40, 40));
    }
}
