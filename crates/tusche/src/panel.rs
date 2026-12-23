//! What a panel is to Tusche.
//!
//! Tusche does not talk to a device. A program gives it a [`Panel`]: something that takes
//! a picture and a list of rectangles to show, each in a [`Mode`], and may say that it is
//! [`Full`]. A [`Profile`] describes the panel's limits; [`Pace`](crate::pace::Pace) can be
//! made from one.

#[allow(unused_imports)]
use crate::prelude::*;

/// A rectangle of the screen, in panel dots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w as i32
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h as i32
    }

    pub fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    /// What both hold.
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (r, b) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        Rect::new(x, y, (r - x).max(0) as u32, (b - y).max(0) as u32)
    }

    /// The least rectangle that holds both.
    pub fn union(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        let (r, b) = (self.right().max(o.right()), self.bottom().max(o.bottom()));
        Rect::new(x, y, (r - x) as u32, (b - y) as u32)
    }
}

/// How a rectangle is driven. Panels name their modes differently (A2, DU, GL16, GC16
/// and others); these are the four kinds a moving picture needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// The quickest: black and white, and only a dot that is black or white now is driven.
    /// For what moves.
    Quick,
    /// Quick, in four greys (black, two greys, white): smoother greys for what moves, on
    /// a panel that has such a mode. A dot is driven from any of the four.
    Quick4,
    /// Black and white, driving a dot from a grey too: for a dot's first change after it
    /// was shown in greys.
    Mono,
    /// The panel's greys, changed dots only, without a flash: for what stands still.
    Grey,
    /// The panel's greys with a flash of every dot: takes shadows away.
    Flash,
}

/// One rectangle to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Update {
    pub rect: Rect,
    pub mode: Mode,
}

/// The whole screen as it should be: one byte a dot, 0 black to 255 white.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    pub pixels: &'a [u8],
    pub width: usize,
    pub height: usize,
}

/// The panel takes no more updates now: the same again a moment later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

pub trait Panel {
    /// Show `updates` of `frame`, all of them or none.
    fn present(&mut self, frame: &Frame, updates: &[Update]) -> Result<(), Full>;
}

/// A panel's limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    /// Updates the driver holds at once before it refuses more.
    pub max_updates: usize,
    /// How long the quick mode takes to turn a dot (ms).
    pub quick_ms: u64,
    /// How long the grey mode takes (ms).
    pub grey_ms: u64,
}

impl Default for Profile {
    /// A common electrophoretic panel behind a driver that queues 64 updates.
    fn default() -> Profile {
        Profile {
            max_updates: 64,
            quick_ms: 120,
            grey_ms: 450,
        }
    }
}

/// A panel that shows nothing and keeps what it was asked to show: for tests, and to see
/// what a program sends.
#[derive(Clone, Debug, Default)]
pub struct Recorder {
    /// Every call that was taken: its updates, in order.
    pub calls: Vec<Vec<Update>>,
    /// The screen as of the last call taken.
    pub screen: Vec<u8>,
    /// While set, the panel is full: calls are refused (and counted).
    pub full: bool,
    pub refused: usize,
}

impl Recorder {
    /// Every update taken, call after call.
    pub fn updates(&self) -> impl Iterator<Item = &Update> {
        self.calls.iter().flatten()
    }
}

impl Panel for Recorder {
    fn present(&mut self, frame: &Frame, updates: &[Update]) -> Result<(), Full> {
        if self.full {
            self.refused += 1;
            return Err(Full);
        }
        self.calls.push(updates.to_vec());
        self.screen.clear();
        self.screen.extend_from_slice(frame.pixels);
        Ok(())
    }
}
