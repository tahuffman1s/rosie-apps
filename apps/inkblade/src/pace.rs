//! Which tiles of the picture go to the panel when: Inkfiend's sender (`apps/inkfiend`,
//! `pace`, itself Inkboy's) with a gap that can be short.
//!
//! In Inkfiend a tile waits 0.12 s before it goes again, the time the panel takes to turn
//! a dot: there a step turns dots all over the view, and a picture sent sooner was never
//! seen whole. Here the camera stands still and a figure keeps the dots inside it, so what
//! turns is a thin edge in front of it and another behind, and **other dots every time**.
//! The panel starts a dot that is idle on its next frame (12 ms) whatever the others are
//! doing. So a moving figure goes out at every look ([`SMOOTH_MS`]), 25 times a second:
//! each edge takes its 0.12 s, and three of them are on their way at once.
//!
//! - **[`STEADY_MS`]** is Inkfiend's gap, for a panel or a system that does not keep up
//!   (the "Motion" setting).
//! - **Changed tiles that touch go together**, when all of them are ready, and a change of
//!   a third of the picture goes as one.
//! - **Never more than the panel takes**: the driver holds 64 updates; at most
//!   [`MAX_IN_FLIGHT`] are counted in flight, and the fuller it is the fewer rectangles
//!   a change is sent in. When the panel says it is full, nothing goes out for a moment,
//!   longer each time it is full again, and then all that waited goes as one picture.

use std::collections::VecDeque;

use crate::raster::{COLS, N, ROWS};

/// The least time between two updates of the same tile (ms): just under the time between
/// two pictures while a line is drawn, the quickest there is.
pub const SMOOTH_MS: u64 = 22;
/// The same, for the time the panel takes to turn a dot.
pub const STEADY_MS: u64 = 120;
/// A change this big (percent of the tiles) is a new view: it goes out whole.
pub const BIG_PERCENT: usize = 30;
pub const MAX_IN_FLIGHT: usize = 36;
/// How long an update is counted as in flight: the quick mode and some more.
const FLIGHT_MS: u64 = 200;
const BACKOFF_MS: u64 = 80;
const BACKOFF_MOST_MS: u64 = 640;
/// The most rectangles one step sends.
const MAX_RECTS: usize = 6;

/// Tiles `col .. col + cols`, `row .. row + rows`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cells {
    pub col: usize,
    pub row: usize,
    pub cols: usize,
    pub rows: usize,
}

impl Cells {
    fn area(&self) -> usize {
        self.cols * self.rows
    }
    fn join(&self, o: &Cells) -> Cells {
        let (c0, r0) = (self.col.min(o.col), self.row.min(o.row));
        let (c1, r1) = (
            (self.col + self.cols).max(o.col + o.cols),
            (self.row + self.rows).max(o.row + o.rows),
        );
        Cells {
            col: c0,
            row: r0,
            cols: c1 - c0,
            rows: r1 - r0,
        }
    }
}

pub struct Sender {
    gap: u64,
    dirty: Vec<bool>,
    sent: Vec<Option<u64>>,
    /// Shown by a full redraw in greys: not yet sent in the quick mode.
    fresh: Vec<bool>,
    flight: VecDeque<u64>,
    paused_until: u64,
    backoff: u64,
    full_ms: Option<u64>,
    recovering: bool,
}

impl Sender {
    pub fn new(gap: u64) -> Sender {
        Sender {
            gap,
            dirty: vec![false; N],
            sent: vec![None; N],
            fresh: vec![true; N],
            flight: VecDeque::new(),
            paused_until: 0,
            backoff: 0,
            full_ms: None,
            recovering: false,
        }
    }
}

/// What goes out now (to be drawn as dots first), all of it at once.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Out {
    /// In the quickest mode.
    pub tiles: Vec<usize>,
    /// For the first time since a full redraw: in the mode that also drives from greys.
    /// (They went first and alone once: a runner that comes to new tiles at every look
    /// then left its own picture behind in the old ones.)
    pub leave: Vec<usize>,
}

impl Sender {
    pub fn mark(&mut self, i: usize) {
        self.dirty[i] = true;
    }

    /// The tile is as the panel has it again.
    pub fn unmark(&mut self, i: usize) {
        self.dirty[i] = false;
    }

    /// The whole picture was drawn by other means.
    pub fn redrawn(&mut self) {
        *self = Sender::new(self.gap);
    }

    pub fn at_rest(&self) -> bool {
        !self.dirty.contains(&true)
    }

    /// The panel took no more: these go again, after a pause.
    pub fn not_sent(&mut self, tiles: &[usize], now_ms: u64) {
        let again = self
            .full_ms
            .is_some_and(|t| now_ms.saturating_sub(t) < 1000);
        self.backoff = if again {
            (self.backoff * 2).min(BACKOFF_MOST_MS)
        } else {
            BACKOFF_MS
        };
        self.full_ms = Some(now_ms);
        self.recovering = true;
        self.paused_until = now_ms + self.backoff;
        self.flight.clear();
        self.flight
            .extend(std::iter::repeat_n(now_ms + FLIGHT_MS, MAX_IN_FLIGHT / 2));
        for &i in tiles {
            self.dirty[i] = true;
            self.sent[i] = None;
        }
    }

    /// The rectangles that `count` updates went out as (for the count in flight).
    pub fn flying(&mut self, count: usize, now_ms: u64) {
        self.flight
            .extend(std::iter::repeat_n(now_ms + FLIGHT_MS, count));
    }

    /// Room for this many more rectangles now.
    pub fn room(&mut self, now_ms: u64) -> usize {
        while self.flight.front().is_some_and(|t| *t <= now_ms) {
            self.flight.pop_front();
        }
        MAX_IN_FLIGHT.saturating_sub(self.flight.len())
    }

    /// Which tiles go to the panel at `now_ms`, if any. `drawing`: the game is still
    /// drawing a big change (its last look changed tiles); a new view waits for it a little.
    pub fn step(&mut self, now_ms: u64) -> Option<Out> {
        let ready =
            |i: usize, s: &Sender| s.sent[i].is_none_or(|t| now_ms.saturating_sub(t) >= s.gap);
        let dirty = self.dirty.iter().filter(|d| **d).count();
        if dirty == 0 || now_ms < self.paused_until || self.room(now_ms) < 2 {
            return None;
        }
        let all_ready = || (0..N).all(|i| !self.dirty[i] || ready(i, self));
        let mask: Vec<bool> = if self.recovering || dirty * 100 >= N * BIG_PERCENT {
            if !all_ready() {
                return None;
            }
            self.dirty.clone()
        } else {
            let mut mask = vec![false; N];
            for piece in pieces(&self.dirty) {
                if piece.iter().all(|&i| ready(i, self)) {
                    piece.iter().for_each(|&i| mask[i] = true);
                }
            }
            mask
        };
        if !mask.contains(&true) {
            return None;
        }
        self.recovering = false;
        let mut out = Out::default();
        for (i, m) in mask.iter().enumerate() {
            if *m {
                self.dirty[i] = false;
                self.sent[i] = Some(now_ms);
                if std::mem::take(&mut self.fresh[i]) {
                    out.leave.push(i);
                } else {
                    out.tiles.push(i);
                }
            }
        }
        Some(out)
    }

    /// How many rectangles one step may send now.
    pub fn most_rects(&mut self, now_ms: u64) -> usize {
        MAX_RECTS.min(self.room(now_ms) / 2).max(1)
    }
}

/// The marked tiles in pieces that touch, at a side or a corner.
fn pieces(mask: &[bool]) -> Vec<Vec<usize>> {
    let mut seen = vec![false; mask.len()];
    let mut out = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut piece = vec![start];
        let mut k = 0;
        while k < piece.len() {
            let (col, row) = ((piece[k] % COLS) as i32, (piece[k] / COLS) as i32);
            k += 1;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (c, r) = (col + dx, row + dy);
                    if c < 0 || r < 0 || c >= COLS as i32 || r >= ROWS as i32 {
                        continue;
                    }
                    let j = r as usize * COLS + c as usize;
                    if mask[j] && !seen[j] {
                        seen[j] = true;
                        piece.push(j);
                    }
                }
            }
        }
        out.push(piece);
    }
    out
}

/// The tiles in at most `max` rectangles: one around each piece, the two whose joining
/// takes in the least joined until they are few enough (the panel drives only the dots
/// that change).
pub fn rects(tiles: &[usize], max: usize) -> Vec<Cells> {
    let mut mask = vec![false; N];
    tiles.iter().for_each(|&i| mask[i] = true);
    let one = |i: usize| Cells {
        col: i % COLS,
        row: i / COLS,
        cols: 1,
        rows: 1,
    };
    let mut v: Vec<Cells> = pieces(&mask)
        .iter()
        .map(|p| p.iter().fold(one(p[0]), |a, &i| a.join(&one(i))))
        .collect();
    while v.len() > max.max(1) {
        let mut best = (usize::MAX, 0, 1);
        for i in 0..v.len() {
            for j in i + 1..v.len() {
                let extra = v[i]
                    .join(&v[j])
                    .area()
                    .saturating_sub(v[i].area() + v[j].area());
                if extra < best.0 {
                    best = (extra, i, j);
                }
            }
        }
        let (_, i, j) = best;
        let joined = v[i].join(&v[j]);
        v.swap_remove(j);
        v[i] = joined;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used() -> Sender {
        let mut s = Sender::new(STEADY_MS);
        s.fresh.fill(false);
        s
    }

    #[test]
    fn a_small_change_goes_out_at_once_then_is_paced() {
        let mut s = used();
        s.mark(5);
        assert_eq!(s.step(1000).unwrap().tiles, vec![5]);
        s.mark(5);
        assert!(
            s.step(1040).is_none(),
            "the panel has not shown it whole yet"
        );
        s.mark(300);
        assert_eq!(
            s.step(1040).unwrap().tiles,
            vec![300],
            "another tile does not wait"
        );
        assert_eq!(s.step(1120).unwrap().tiles, vec![5]);
    }

    #[test]
    fn touching_tiles_go_together() {
        let mut s = used();
        s.mark(10);
        s.step(0);
        s.mark(10);
        s.mark(11);
        assert!(
            s.step(50).is_none(),
            "11 is ready but 10, which touches it, is not"
        );
        assert_eq!(s.step(120).unwrap().tiles, vec![10, 11]);
    }

    #[test]
    fn a_new_view_goes_out_whole() {
        let mut s = used();
        s.mark(0);
        s.step(0);
        for i in 0..N {
            s.mark(i);
        }
        assert!(
            s.step(60).is_none(),
            "tile 0 is not ready: nothing of the view goes"
        );
        let out = s.step(120).unwrap();
        assert_eq!(out.tiles.len(), N);
        assert!(out.leave.is_empty());
        assert!(s.at_rest());
    }

    #[test]
    fn after_a_redraw_tiles_leave_the_greys_and_hold_nobody_up() {
        let mut s = Sender::new(STEADY_MS);
        s.mark(7);
        assert_eq!(s.step(0).unwrap().leave, vec![7]);
        s.mark(7);
        s.mark(8);
        let out = s.step(200).unwrap();
        assert_eq!((out.tiles, out.leave), (vec![7], vec![8]));
    }

    #[test]
    fn a_full_panel_pauses_then_sends_all_that_waited() {
        let mut s = used();
        s.mark(1);
        s.mark(200);
        let out = s.step(0).unwrap();
        s.not_sent(&out.tiles, 0);
        s.mark(400);
        assert!(s.step(40).is_none());
        let out = s.step(BACKOFF_MS.max(STEADY_MS)).unwrap();
        assert_eq!(out.tiles, vec![1, 200, 400]);
    }

    #[test]
    fn a_figure_that_walks_goes_out_at_every_look() {
        let mut s = Sender::new(SMOOTH_MS);
        s.fresh.fill(false);
        let mut sent = 0;
        for look in 0..100u64 {
            s.mark(100 + look as usize % 3);
            s.mark(101 + look as usize % 3);
            if let Some(out) = s.step(look * 40) {
                sent += 1;
                s.flying(rects(&out.tiles, 6).len(), look * 40);
            }
        }
        assert_eq!(sent, 100);
    }

    #[test]
    fn rectangles_cover_every_tile() {
        let tiles: Vec<usize> = (0..N).filter(|i| i % 7 == 0).collect();
        let r = rects(&tiles, 6);
        assert!(r.len() <= 6);
        for &i in &tiles {
            let (c, w) = (i % COLS, i / COLS);
            assert!(r
                .iter()
                .any(|x| c >= x.col && c < x.col + x.cols && w >= x.row && w < x.row + x.rows));
        }
    }
}
