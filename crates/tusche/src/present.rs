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
//! # Sixty looks a second, and dot by dot
//!
//! A tile is the least that is sent, but a panel drives every dot by itself: it starts a
//! dot that is idle on its next frame, whatever the dots beside it are doing. So a
//! picture can be looked at and sent far more often than a dot takes to turn
//! ([`Pace::looks`]), and there are two ways to do it:
//!
//! - **Tile by tile** (as ever): a tile goes out at every look. A dot that is asked to
//!   turn again on its way is turned round where it is, if the panel can do that. This
//!   keeps the panel closest to the picture, and is the way to take where it works.
//! - **Dot by dot** ([`Options::per_dot`]): the presenter remembers for every dot when it
//!   will have finished turning, and gives the panel a tile with only the dots that are
//!   free changed; a dot on its way keeps what it was given and follows when it has
//!   arrived. No dot is ever turned round, so every turn is a whole one. It is for a
//!   panel or a driver that cannot turn a dot round (there, an update that touches a
//!   dot on its way has to wait for it). What moves leaves a longer trail this way.
//!
//! - **By its speed** ([`Options::by_speed`]): tile by tile, but a tile is held back when
//!   too many of the dots it would turn are still on their way. Where the picture moves
//!   gently (an edge that comes to new dots at every look) nothing is on its way and the
//!   tile goes out at every look; where it moves fast, the tile waits and then goes as a
//!   whole picture, instead of as a blur of dots turned round.
//!
//! `examples/sixty.rs` films both beside the steady pace on the simulated panel and
//! measures how far each is from the picture: with dots that can be turned round, tile
//! by tile at sixty looks is the closest (about a quarter less wrong than a tile every
//! 0.12 s), and dot by dot is no closer than the steady pace. Nothing makes a dot turn
//! faster: what moves quickly is a blur at sixty looks either way.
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

#[allow(unused_imports)]
use crate::prelude::*;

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

/// Pacing a tile by how fast its picture moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BySpeed {
    /// How long a dot takes to turn in the quick mode (ms).
    pub dot_ms: u64,
    /// A tile goes out at once when no more than this share (percent) of the dots it
    /// would turn are still on their way from an earlier picture; otherwise it is held
    /// until they have arrived.
    pub turn_percent: u8,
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
    /// Pace every dot by itself: how long a dot takes to turn in the quick mode (ms).
    /// For a panel that cannot turn a dot round on its way; see the module text.
    pub per_dot: Option<u64>,
    /// Send a tile at once where what moves in it moves gently, and hold it where it
    /// moves fast. See the module text, "by its speed".
    pub by_speed: Option<BySpeed>,
    /// The mode for what moves: [`Mode::Quick`], or [`Mode::Quick4`] for a picture drawn
    /// in four greys.
    pub quick: Mode,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            join: Join::Runs,
            skip_unchanged: true,
            whole_after_full: false,
            rest: None,
            per_dot: None,
            by_speed: None,
            quick: Mode::Quick,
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
    /// Dot by dot: when each dot of the area will have turned (ms), and the whole screen
    /// as the panel is given it (the picture's area as in `shown`).
    busy: Vec<u64>,
    out: Vec<u8>,
    /// What is given to the panel is cut to this (of the screen), if set.
    clip: Option<Rect>,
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
            busy: Vec::new(),
            out: Vec::new(),
            clip: None,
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

    fn clipped(&self, r: Rect) -> Rect {
        self.clip.map_or(r, |c| r.intersect(&c))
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

    /// Cut what is given to the panel to `clip` (of the screen): for a picture that
    /// does not fill its tiles. A tile is still drawn and kept whole.
    pub fn set_clip(&mut self, clip: Option<Rect>) {
        self.clip = clip;
    }

    /// Another way of presenting from now on; what waits and what the panel has is kept.
    pub fn set_options(&mut self, opts: Options) {
        self.opts = opts;
    }

    /// Whether the panel has tile `i` as the screen `pixels` has it.
    pub fn is_shown(&self, i: usize, pixels: &[u8], stride: usize) -> bool {
        self.differs(i, pixels, stride) == 0
    }

    /// Tile `i` went to the panel by other means, as the screen `pixels` has it.
    pub fn sent(&mut self, i: usize, pixels: &[u8], stride: usize) {
        self.keep(i, pixels, stride);
        if !self.out.is_empty() {
            self.land(i, stride, None);
        }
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
        core::mem::take(&mut self.stats)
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
        self.busy.clear();
        self.out.clear();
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

    /// Tile `i` as the panel can take it now, into `out`, and how many dots go and how
    /// many must wait. Dot by dot (`whole` none): the dots that are free and should be
    /// other than they are go, the rest stay as the panel has them. By its speed
    /// (`whole` a percentage): every dot that should change goes, on its way or not,
    /// unless more than that share of them are on their way: then none goes.
    fn stage(
        &mut self,
        i: usize,
        pixels: &[u8],
        stride: usize,
        now_ms: u64,
        whole: Option<u8>,
    ) -> (usize, usize) {
        let (t, w) = (self.tile, self.area.w as usize);
        let (x, y) = (i % self.grid.cols * t, i / self.grid.cols * t);
        let (mut free, mut busy) = (0, 0);
        for row in y..y + t {
            let o = (self.area.y as usize + row) * stride + self.area.x as usize + x;
            let at = row * w + x;
            if pixels[o..o + t] == self.shown[at..at + t] {
                continue;
            }
            for k in 0..t {
                if pixels[o + k] != self.shown[at + k] {
                    if self.busy[at + k] <= now_ms {
                        self.out[o + k] = pixels[o + k];
                        free += 1;
                    } else {
                        busy += 1;
                    }
                }
            }
        }
        let Some(percent) = whole else {
            return (free, busy);
        };
        if busy * 100 > (free + busy) * percent as usize {
            // Too much of it is on its way: nothing of it goes.
            self.land(i, stride, None);
            return (0, free + busy);
        }
        if busy > 0 {
            for row in y..y + t {
                let o = (self.area.y as usize + row) * stride + self.area.x as usize + x;
                self.out[o..o + t].copy_from_slice(&pixels[o..o + t]);
            }
        }
        (free + busy, 0)
    }

    /// Dot by dot: the panel took tile `i` as `out` has it (its dots are on their way
    /// until `until`), or did not (`out` is put back).
    fn land(&mut self, i: usize, stride: usize, until: Option<u64>) {
        let (t, w) = (self.tile, self.area.w as usize);
        let (x, y) = (i % self.grid.cols * t, i / self.grid.cols * t);
        for row in y..y + t {
            let o = (self.area.y as usize + row) * stride + self.area.x as usize + x;
            let at = row * w + x;
            for k in 0..t {
                if self.out[o + k] != self.shown[at + k] {
                    match until {
                        Some(until) => {
                            self.shown[at + k] = self.out[o + k];
                            self.busy[at + k] = until;
                        }
                        None => self.out[o + k] = self.shown[at + k],
                    }
                }
            }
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
        if core::mem::take(&mut self.moved) {
            self.changed_ms = now_ms;
        }
        let Some(out) = self.sender.step(now_ms) else {
            return self.rest(now_ms, panel, pixels, stride, draw);
        };
        // Dot by dot or by its speed: how long a dot takes, and the share of dots on
        // their way a tile may go with (by its speed only).
        let whole = self.opts.by_speed.map(|b| b.turn_percent);
        let dot_ms = self.opts.by_speed.map(|b| b.dot_ms).or(self.opts.per_dot);
        if dot_ms.is_some() && self.out.len() != pixels.len() {
            // The screen as the panel is given it: the picture's area as the panel has it.
            self.out = pixels.to_vec();
            self.busy = vec![0; self.shown.len()];
            let (w, a) = (self.area.w as usize, self.area);
            for row in 0..a.h as usize {
                let o = (a.y as usize + row) * stride + a.x as usize;
                self.out[o..o + w].copy_from_slice(&self.shown[row * w..(row + 1) * w]);
            }
        }
        let mut updates: Vec<Update> = Vec::new();
        let mut sent: Vec<usize> = Vec::new();
        // Dot by dot: tiles with dots that could not go yet.
        let mut later: Vec<usize> = Vec::new();
        let mut dots = 0;
        let mut most = None;
        // Those that leave the greys first: the quickest mode would count their dots as
        // shown without driving them.
        for (part, mode) in [
            (
                &out.leave,
                if self.opts.quick == Mode::Quick {
                    Mode::Mono
                } else {
                    self.opts.quick
                },
            ),
            (&out.tiles, self.opts.quick),
        ] {
            let mut new = Vec::with_capacity(part.len());
            for &i in part {
                draw(i, self.tile_rect(i), Pass::Quick, pixels);
                let turned = match dot_ms {
                    Some(_) => {
                        let (go, wait) = self.stage(i, pixels, stride, now_ms, whole);
                        if wait > 0 {
                            later.push(i);
                        }
                        go
                    }
                    None => self.differs(i, pixels, stride),
                };
                if turned > 0 || (!self.opts.skip_unchanged && dot_ms.is_none()) {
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
                rect: self.clipped(self.cells_rect(c)),
                mode,
            }));
            sent.append(&mut new);
        }
        // What must wait is due again at the next look.
        later.iter().for_each(|&i| self.sender.mark(i));
        if sent.is_empty() {
            return Flush::Unchanged;
        }
        let height = pixels.len() / stride.max(1);
        let given = match dot_ms {
            Some(_) => panel.present(
                &Frame {
                    pixels: &self.out,
                    width: stride,
                    height,
                },
                &updates,
            ),
            None => panel.present(
                &Frame {
                    pixels,
                    width: stride,
                    height,
                },
                &updates,
            ),
        };
        if given.is_err() {
            self.stats.refused += 1;
            if dot_ms.is_some() {
                sent.iter().for_each(|&i| self.land(i, stride, None));
            }
            self.sender.not_sent(&sent, now_ms);
            return Flush::Full;
        }
        self.sender.flying(updates.len(), now_ms);
        for &i in &sent {
            match dot_ms {
                Some(ms) => self.land(i, stride, Some(now_ms + ms)),
                None => self.keep(i, pixels, stride),
            }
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
    fn dot_by_dot_no_dot_is_asked_to_turn_on_its_way() {
        use crate::{Profile, SimPanel};
        // A bar that slides a dot at every look, sixty looks a second, for a second.
        let run = |per_dot: Option<u64>| {
            let profile = Profile::default();
            let mut c = Canvas::new(200, 120);
            c.set_tiles(AREA, 20);
            c.fill(Ink::White);
            c.take_damage(&mut Vec::new());
            let mut p = Presenter::new(
                AREA,
                20,
                Pace::looks(&profile, 60),
                Options {
                    per_dot,
                    ..Options::default()
                },
            );
            p.redrawn_quick(&c.frame());
            let mut panel = SimPanel::new(200, 120, profile);
            for look in 0..60u64 {
                let now = look * 1000 / 60;
                c.fill(Ink::White);
                c.rect(Rect::new(30 + look as i32, 30, 12, 60), Ink::Black);
                p.flush_canvas(now, panel.at(now), &mut c);
            }
            // It stops: what is owed still goes, and the panel ends as the picture is.
            for look in 60..90u64 {
                let now = look * 1000 / 60;
                p.flush_canvas(now, panel.at(now), &mut c);
            }
            assert!(p.at_rest(), "nothing is left waiting");
            let wrong = panel
                .view(3000)
                .iter()
                .zip(c.pixels())
                .filter(|(a, b)| a.abs_diff(**b) > 70)
                .count();
            assert_eq!(wrong, 0, "the picture has arrived");
            (panel.wear(), p.stats())
        };
        let (tiles, _) = run(None);
        let (dots, stats) = run(Some(120));
        assert!(
            tiles.turned_round > 200,
            "tile by tile, dots are turned round: {}",
            tiles.turned_round
        );
        assert_eq!(dots.turned_round, 0);
        assert_eq!((dots.refused, stats.refused), (0, 0));
        assert!(dots.quick_turns <= tiles.quick_turns);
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
