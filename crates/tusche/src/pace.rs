//! Which tiles of the picture go to the panel when.
//!
//! A [`Sender`] is told which tiles changed ([`mark`](Sender::mark)) and asked, with the
//! time, what goes out now ([`step`](Sender::step)). It is pure: it sends nothing itself
//! and time is passed in. What it decides by is a [`Pace`]:
//!
//! - **A small change goes out at once.** A tile that stood still is sent the moment it
//!   changes; one that keeps changing is sent again only after [`Pace::gap_ms`], so that
//!   every picture of it that is shown is shown whole. Other tiles do not wait for it.
//! - **Changed tiles that touch go together**, when all of them are ready: a thing that
//!   moves is never shown half here and half there.
//! - **A big change goes out whole.** When [`Pace::big_percent`] of the tiles changed,
//!   sending each as it is ready shows a patchwork of two pictures; the whole change waits
//!   until every tile in it is ready (and, with [`Pace::settle_ms`], until the program has
//!   finished drawing it) and goes out as one picture.
//! - **Never more than the panel takes.** Updates are counted in flight for
//!   [`Pace::flight_ms`], at most [`Pace::max_in_flight`]. When the panel says it is full
//!   ([`not_sent`](Sender::not_sent)) nothing goes out for a moment, longer each time it
//!   is full again, and then all that waited goes as one picture.
//! - **Leaving the greys.** The quickest mode drives a dot only from black or white. A
//!   tile last shown by a full redraw (in greys) goes out in [`Out::leave`] the first time
//!   it changes, to be sent in the mode that also drives from greys.

#[allow(unused_imports)]
use crate::prelude::*;

use alloc::collections::VecDeque;

use crate::panel::Profile;
use crate::tiles::{self, Grid};

/// How tiles that leave a full redraw's greys go out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    /// First and alone: the other tiles of the change wait for the next step.
    First,
    /// With the others, in the same step. (Sent first and alone, a figure that comes to
    /// new tiles at every look leaves its picture behind in the old ones.)
    Together,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    /// The least time between two updates of the same tile (ms): what the quick mode
    /// takes to show it whole, or less where few dots turn at a time.
    pub gap_ms: u64,
    /// A change this big (a share of the tiles, in percent) goes out whole.
    pub big_percent: usize,
    /// A big change also waits until a look found nothing changed
    /// ([`looked`](Sender::looked)), or this long (ms). `None`: it does not wait.
    pub settle_ms: Option<u64>,
    /// The most updates counted in flight: well below what the driver holds.
    pub max_in_flight: usize,
    /// How long an update is counted as in flight (ms).
    pub flight_ms: u64,
    /// When the panel is full nothing is sent for this long (ms), then twice as long each
    /// time it is full again within a second, up to the most.
    pub backoff_ms: u64,
    pub backoff_most_ms: u64,
    /// The most rectangles one step is sent as.
    pub max_rects: usize,
    pub leave: Leave,
}

impl Default for Pace {
    fn default() -> Pace {
        Pace::of(&Profile::default())
    }
}

impl Pace {
    /// A pace for a panel: half of what its driver holds in flight, a tile again when the
    /// quick mode has shown it.
    pub fn of(p: &Profile) -> Pace {
        Pace {
            gap_ms: p.quick_ms,
            big_percent: 30,
            settle_ms: None,
            max_in_flight: p.max_updates / 2,
            flight_ms: p.quick_ms * 5 / 2,
            backoff_ms: 80,
            backoff_most_ms: 640,
            max_rects: 6,
            leave: Leave::Together,
        }
    }

    /// A pace for a picture that is looked at `per_second` times a second and sent dot
    /// by dot ([`Options::per_dot`](crate::present::Options::per_dot)): a tile may go at
    /// every look, since each of its dots is paced by itself, and an update is counted
    /// in flight for as long as the quick mode takes and a little more. The rectangles
    /// a look is sent as are as many as the driver has room for at that rate.
    pub fn looks(p: &Profile, per_second: u64) -> Pace {
        let look_ms = (1000 / per_second.max(1)).max(1);
        let flight_ms = p.quick_ms + 2 * look_ms;
        let max_in_flight = p.max_updates * 3 / 4;
        Pace {
            gap_ms: look_ms.saturating_sub(2),
            big_percent: 30,
            settle_ms: None,
            max_in_flight,
            flight_ms,
            backoff_ms: 80,
            backoff_most_ms: 640,
            max_rects: (max_in_flight as u64 * look_ms / flight_ms).clamp(1, 6) as usize,
            leave: Leave::Together,
        }
    }
}

/// What goes out now. The tiles are to be drawn first; all of it is sent at once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Out {
    /// In the quickest mode.
    pub tiles: Vec<usize>,
    /// For the first time since a full redraw: in the mode that also drives from greys.
    pub leave: Vec<usize>,
    /// The first step after the panel was full: all that waited, best sent as one
    /// rectangle.
    pub recovered: bool,
}

impl Out {
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty() && self.leave.is_empty()
    }
}

pub struct Sender {
    grid: Grid,
    pace: Pace,
    dirty: Vec<bool>,
    sent: Vec<Option<u64>>,
    /// Shown by a full redraw: not yet sent in the quick mode.
    fresh: Vec<bool>,
    /// How many tiles the last look found changed.
    last_changes: usize,
    /// When a big change began to wait.
    big_since: Option<u64>,
    flight: VecDeque<u64>,
    /// The panel was full: nothing goes out before this (ms), how long that pause was,
    /// and when it was last full. `recovering`: nothing went out since.
    paused_until: u64,
    backoff: u64,
    full_ms: Option<u64>,
    recovering: bool,
}

impl Sender {
    /// A sender for a picture that a full redraw has just shown.
    pub fn new(grid: Grid, pace: Pace) -> Sender {
        let n = grid.len();
        Sender {
            grid,
            pace,
            dirty: vec![false; n],
            sent: vec![None; n],
            fresh: vec![true; n],
            last_changes: 0,
            big_since: None,
            flight: VecDeque::new(),
            paused_until: 0,
            backoff: 0,
            full_ms: None,
            recovering: false,
        }
    }

    pub fn grid(&self) -> Grid {
        self.grid
    }

    pub fn pace(&self) -> &Pace {
        &self.pace
    }

    /// Another pace from now on; what waits and what is in flight is kept.
    pub fn set_pace(&mut self, pace: Pace) {
        self.pace = pace;
    }

    /// Tile `i` changed.
    pub fn mark(&mut self, i: usize) {
        self.dirty[i] = true;
    }

    /// Tile `i` is as the panel has it again.
    pub fn unmark(&mut self, i: usize) {
        self.dirty[i] = false;
    }

    /// Whether tile `i` waits to go out.
    pub fn marked(&self, i: usize) -> bool {
        self.dirty[i]
    }

    /// A look at the picture found `changes` tiles changed (for [`Pace::settle_ms`]).
    pub fn looked(&mut self, changes: usize) {
        self.last_changes = changes;
    }

    /// The whole picture was drawn by other means (a full redraw, in greys).
    pub fn redrawn(&mut self) {
        *self = Sender::new(self.grid, self.pace);
    }

    /// The whole picture is on the panel in black and white: no tile has greys to leave.
    pub fn settled(&mut self) {
        self.fresh.fill(false);
    }

    /// Nothing waits to go to the panel.
    pub fn at_rest(&self) -> bool {
        !self.dirty.contains(&true)
    }

    /// The panel took no more: these tiles go again, after a pause, so as not to pile
    /// more onto a panel that is behind.
    pub fn not_sent(&mut self, tiles: &[usize], now_ms: u64) {
        // Full again soon after it was: a longer pause.
        let again = self
            .full_ms
            .is_some_and(|t| now_ms.saturating_sub(t) < 1000);
        self.backoff = if again {
            (self.backoff * 2).min(self.pace.backoff_most_ms)
        } else {
            self.pace.backoff_ms
        };
        self.full_ms = Some(now_ms);
        self.recovering = true;
        self.paused_until = now_ms + self.backoff;
        // What went out before the panel was full counts as in flight a while yet.
        self.flight.clear();
        self.flight.extend(core::iter::repeat_n(
            now_ms + self.pace.flight_ms,
            self.pace.max_in_flight / 2,
        ));
        for &i in tiles {
            self.dirty[i] = true;
            self.sent[i] = None;
        }
    }

    /// `count` updates (rectangles) went out now.
    pub fn flying(&mut self, count: usize, now_ms: u64) {
        self.flight
            .extend(core::iter::repeat_n(now_ms + self.pace.flight_ms, count));
    }

    /// `count` updates went out now that the panel is busy with for `ms` (a mode slower
    /// than the quick one).
    pub fn flying_for(&mut self, count: usize, now_ms: u64, ms: u64) {
        self.flight.extend(core::iter::repeat_n(now_ms + ms, count));
        // Kept in the order they land.
        self.flight.make_contiguous().sort_unstable();
    }

    /// These tiles are on the panel in its greys now (they were shown in a grey mode):
    /// the next time one changes it leaves the greys ([`Out::leave`]).
    pub fn freshen(&mut self, tiles: &[usize]) {
        tiles.iter().for_each(|&i| self.fresh[i] = true);
    }

    /// Room for this many more updates now.
    pub fn room(&mut self, now_ms: u64) -> usize {
        while self.flight.front().is_some_and(|t| *t <= now_ms) {
            self.flight.pop_front();
        }
        self.pace.max_in_flight.saturating_sub(self.flight.len())
    }

    /// How many rectangles one step may be sent as now: fewer the fuller the panel is.
    pub fn most_rects(&mut self, now_ms: u64) -> usize {
        self.pace.max_rects.min(self.room(now_ms) / 2).max(1)
    }

    /// Which tiles go to the panel at `now_ms`, if any. The caller draws them, sends them
    /// (see [`tiles::rects`]) and says how it went: [`flying`](Self::flying) or
    /// [`not_sent`](Self::not_sent).
    pub fn step(&mut self, now_ms: u64) -> Option<Out> {
        let n = self.grid.len();
        let room = self.room(now_ms);
        let gap = self.pace.gap_ms;
        let ready =
            |i: usize, s: &Sender| s.sent[i].is_none_or(|t| now_ms.saturating_sub(t) >= gap);
        let dirty = self.dirty.iter().filter(|d| **d).count();
        if dirty == 0 {
            self.big_since = None;
            return None;
        }
        if now_ms < self.paused_until || room < 2 {
            return None;
        }
        let recovering = self.recovering;
        let all_ready = |s: &Sender| (0..n).all(|i| !s.dirty[i] || ready(i, s));
        let mask: Vec<bool> = if recovering {
            // Coming back after the panel was full: all that waited, as one picture.
            if !all_ready(self) {
                return None;
            }
            self.dirty.clone()
        } else if dirty * 100 >= n * self.pace.big_percent {
            // A new picture: all of it together, when all of it is ready and drawn.
            let since = *self.big_since.get_or_insert(now_ms);
            let drawn = self
                .pace
                .settle_ms
                .is_none_or(|hold| self.last_changes == 0 || now_ms.saturating_sub(since) >= hold);
            if !(all_ready(self) && drawn) {
                return None;
            }
            self.big_since = None;
            self.dirty.clone()
        } else {
            self.big_since = None;
            let mut mask = vec![false; n];
            for piece in tiles::pieces(&self.dirty, self.grid) {
                if piece.iter().all(|&i| ready(i, self)) {
                    piece.iter().for_each(|&i| mask[i] = true);
                }
            }
            mask
        };
        if !mask.contains(&true) {
            return None;
        }
        let mut out = Out {
            recovered: recovering,
            ..Out::default()
        };
        let alone =
            self.pace.leave == Leave::First && mask.iter().zip(&self.fresh).any(|(m, f)| *m && *f);
        self.recovering = false;
        for i in 0..n {
            if !mask[i] || (alone && !self.fresh[i]) {
                continue;
            }
            self.dirty[i] = false;
            self.sent[i] = Some(now_ms);
            if core::mem::take(&mut self.fresh[i]) {
                out.leave.push(i);
            } else {
                out.tiles.push(i);
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiles::{rects, Join};

    const GRID: Grid = Grid::new(40, 25);

    fn pace() -> Pace {
        Pace {
            gap_ms: 120,
            max_in_flight: 32,
            flight_ms: 300,
            ..Pace::default()
        }
    }

    fn used(p: Pace) -> Sender {
        let mut s = Sender::new(GRID, p);
        s.settled();
        s
    }

    #[test]
    fn a_small_change_goes_out_at_once_then_is_paced() {
        let mut s = used(pace());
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
        let mut s = used(pace());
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
    fn a_big_change_goes_out_whole_and_waits_to_be_drawn_when_asked() {
        let mut s = used(pace());
        s.mark(0);
        s.step(0);
        (0..GRID.len()).for_each(|i| s.mark(i));
        assert!(
            s.step(60).is_none(),
            "tile 0 is not ready: nothing of it goes"
        );
        assert_eq!(s.step(120).unwrap().tiles.len(), GRID.len());
        assert!(s.at_rest());

        let mut s = used(Pace {
            settle_ms: Some(100),
            ..pace()
        });
        (0..GRID.len()).for_each(|i| s.mark(i));
        s.looked(GRID.len());
        assert!(s.step(0).is_none(), "the program is still drawing");
        assert!(s.step(60).is_none());
        s.looked(0);
        assert!(s.step(70).is_some(), "a look found nothing new");
    }

    #[test]
    fn tiles_leave_the_greys_first_or_together() {
        let mut s = Sender::new(
            GRID,
            Pace {
                leave: Leave::First,
                ..pace()
            },
        );
        s.mark(7);
        assert_eq!(s.step(0).unwrap().leave, vec![7]);
        s.mark(7);
        s.mark(8);
        let out = s.step(200).unwrap();
        assert_eq!(
            (out.tiles, out.leave),
            (vec![], vec![8]),
            "8 alone; 7 waits a step"
        );
        assert_eq!(s.step(200).unwrap().tiles, vec![7]);

        let mut s = Sender::new(
            GRID,
            Pace {
                leave: Leave::Together,
                ..pace()
            },
        );
        s.mark(7);
        s.step(0);
        s.mark(7);
        s.mark(8);
        let out = s.step(200).unwrap();
        assert_eq!((out.tiles, out.leave), (vec![7], vec![8]));
    }

    #[test]
    fn a_full_panel_pauses_then_sends_all_that_waited() {
        let mut s = used(pace());
        s.mark(1);
        s.mark(200);
        let out = s.step(0).unwrap();
        s.not_sent(&out.tiles, 0);
        s.mark(400);
        assert!(s.step(40).is_none());
        let out = s.step(120).unwrap();
        assert_eq!(out.tiles, vec![1, 200, 400]);
        assert!(out.recovered);
    }

    #[test]
    fn the_panel_is_never_given_more_than_it_takes() {
        let mut s = used(Pace {
            gap_ms: 0,
            ..pace()
        });
        let mut flying: VecDeque<u64> = VecDeque::new();
        for look in 0..400u64 {
            let now = look * 10;
            for k in 0..12 {
                s.mark(((look * 37 + k * 91) % GRID.len() as u64) as usize);
            }
            if let Some(out) = s.step(now) {
                let most = s.most_rects(now);
                let n = rects(&out.tiles, GRID, most, Join::Runs).len();
                s.flying(n, now);
                flying.extend(core::iter::repeat_n(now + 300, n));
            }
            while flying.front().is_some_and(|t| *t <= now) {
                flying.pop_front();
            }
            assert!(flying.len() <= 32 + 6, "{} in flight", flying.len());
        }
    }
}
