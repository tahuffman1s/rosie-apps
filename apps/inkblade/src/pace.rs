//! Which tiles of the picture go to the panel when: Tusche's sender (`crates/tusche`,
//! `pace`), as Inkfiend has it, with a gap that can be short.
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

use tusche::tiles::{self, Grid, Join};
use tusche::{Leave, Pace};

pub use tusche::tiles::Cells;
pub use tusche::{Out, Sender};

use crate::raster::{COLS, ROWS};

/// The least time between two updates of the same tile (ms): just under the time between
/// two pictures while a line is drawn, the quickest there is.
pub const SMOOTH_MS: u64 = 22;
/// The same, for the time the panel takes to turn a dot.
pub const STEADY_MS: u64 = 120;
/// The same, for a picture looked at 60 times a second: a tile at every look.
pub const QUICK_MS: u64 = 14;
/// A change this big (percent of the tiles) is a new view: it goes out whole.
pub const BIG_PERCENT: usize = 30;
pub const MAX_IN_FLIGHT: usize = 36;

/// The picture's tiles.
pub const GRID: Grid = Grid::new(COLS, ROWS);

/// The pace for a gap: an update counts as in flight for the quick mode and some more;
/// tiles that leave a full redraw's greys go with the others (they went first and alone
/// once: a runner that comes to new tiles at every look then left its own picture behind
/// in the old ones).
pub fn pace(gap_ms: u64) -> Pace {
    Pace {
        gap_ms,
        big_percent: BIG_PERCENT,
        settle_ms: None,
        max_in_flight: MAX_IN_FLIGHT,
        flight_ms: 200,
        backoff_ms: 80,
        backoff_most_ms: 640,
        max_rects: 6,
        leave: Leave::Together,
    }
}

/// A sender for a picture that a full redraw has just shown.
pub fn sender(gap_ms: u64) -> Sender {
    Sender::new(GRID, pace(gap_ms))
}

/// The tiles in at most `max` rectangles: one around each piece, the two whose joining
/// takes in the least joined until they are few enough (the panel drives only the dots
/// that change).
pub fn rects(tiles: &[usize], max: usize) -> Vec<Cells> {
    tiles::rects(tiles, GRID, max, Join::Pieces)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_that_walks_goes_out_at_every_look() {
        let mut s = sender(SMOOTH_MS);
        s.settled();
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
    fn after_a_redraw_tiles_leave_the_greys_and_hold_nobody_up() {
        let mut s = sender(STEADY_MS);
        s.mark(7);
        assert_eq!(s.step(0).unwrap().leave, vec![7]);
        s.mark(7);
        s.mark(8);
        let out = s.step(200).unwrap();
        assert_eq!((out.tiles, out.leave), (vec![7], vec![8]));
    }
}
